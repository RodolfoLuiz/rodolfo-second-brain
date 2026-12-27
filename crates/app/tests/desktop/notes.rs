use std::thread;
use std::time::Duration;

use adapter_system::FileLog;
use app::{Layout, compose};
use notes::NoteDraft;
use serde_json::{Value, json};
use spaces::SpaceKind;

use crate::harness::{App, Home, serial, wait_for};

const PASTE: &str = "(async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 220;
    canvas.height = 90;
    const context = canvas.getContext('2d');
    context.fillStyle = '#0550ae';
    context.fillRect(0, 0, 220, 90);
    const blob = await new Promise(resolve => canvas.toBlob(resolve, 'image/png'));
    const data = new DataTransfer();
    data.items.add(new File([blob], 'figura.png', { type: 'image/png' }));
    const event = new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true });
    document.querySelector('.cm-content').dispatchEvent(event);
    return true;
})()";

const IMAGE_SHOWN: &str =
    "[...document.querySelectorAll('.sb-preview img')].some(i => i.complete && i.naturalWidth === 220)";

fn body(home: &Home, title: &str) -> String {
    let sql = format!("SELECT body FROM note WHERE title = '{title}'");
    home.text(&sql).unwrap_or_default()
}

fn wait_body(home: &Home, title: &str, part: &str) {
    wait_for(part, || body(home, title).contains(part).then_some(()));
}

fn study_with_note(home: &Home, space: &str, title: &str) -> App {
    let mut app = App::ready(home);
    app.create_space(space);
    app.open_space(space);
    app.create_note(title);
    app
}

#[test]
fn criar_um_estudo() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    app.create_space("Francês");
    app.open_space("Francês");
    app.wait_text(".page", "Nenhuma nota ainda");
    app.wait_text("#links", "(0)");
    assert_eq!(home.text("SELECT kind FROM space").as_deref(), Some("study"));
    assert_eq!(home.text("SELECT count(*) || '' FROM space_link").as_deref(), Some("0"));
    app.control('2');
    app.wait_text(".page", "Nenhum projeto ainda");
    app.close();
}

#[test]
fn nome_repetido() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    app.create_space("Francês");
    app.type_text("francês");
    app.enter();
    app.wait_text("[role=alert]", "Já existe um espaço ativo desse tipo com esse nome");
    app.screenshot("10-nome-repetido");
    assert_eq!(home.text("SELECT count(*) || '' FROM space").as_deref(), Some("1"));
    app.close();
}

#[test]
fn nota_com_formula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "Euler");
    let text = "## Identidade\n\nVale $e^{i\\pi} + 1 = 0$ e:\n\n$$\\sum_{k=1}^{n} k = \\frac{n(n+1)}{2}$$\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```python\nprint(1)\n```\n";
    app.type_text(text);
    app.control('e');
    app.wait_frame("document.querySelectorAll('.sb-preview math').length === 2");
    app.wait_text("#toggle-mode", "Editar");
    app.screenshot("03-visualizacao-formula");
    app.control('e');
    app.wait_editor();
    assert_eq!(app.editor_text(), text);
    wait_for("the saved text", || (body(&home, "Euler") == text).then_some(()));
    app.close();
}

#[test]
fn reabrir_o_app() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    app.create_space("ML");
    app.screenshot("01-estudos");
    app.open_space("ML");
    app.create_note("Regressão linear");
    app.type_text("A última edição.");
    thread::sleep(Duration::from_secs(2));
    app.screenshot("02-editor");
    drop(app);

    let mut app = App::ready(&home);
    app.open_space("ML");
    app.screenshot("04-estudo");
    app.tab_to("Regressão linear");
    app.enter();
    app.wait_editor();
    assert_eq!(app.editor_text(), "A última edição.");
    app.close();
}

#[test]
fn fechar_a_janela_logo_apos_digitar_grava_o_texto() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "Rápida");
    app.type_text("sem esperar");
    app.close();
    assert_eq!(body(&home, "Rápida"), "sem esperar");
}

#[test]
fn falha_ao_salvar() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "Frágil");
    app.type_text("antes. ");
    wait_body(&home, "Frágil", "antes.");
    home.sql()
        .execute_batch("CREATE TRIGGER fail BEFORE UPDATE ON note BEGIN SELECT RAISE(ABORT, 'disco cheio'); END")
        .expect("trigger");
    app.type_text("depois");
    app.wait_text("#save-error", "A nota não foi salva");
    assert_eq!(app.editor_text(), "antes. depois");
    app.screenshot("11-falha-ao-salvar");

    app.escape();
    app.wait_text("[role=alert]", "Sair sem salvar");
    assert_eq!(app.editor_text(), "antes. depois");
    app.screenshot("12-sair-sem-salvar");

    app.ask_to_close();
    app.wait_text("[role=alert]", "Fechar sem salvar");
    thread::sleep(Duration::from_millis(500));
    assert!(!app.exited(), "the window closed without warning");
    assert_eq!(app.page.eval("document.visibilityState"), json!("visible"));
    assert_eq!(app.editor_text(), "antes. depois");

    home.sql().execute_batch("DROP TRIGGER fail").expect("drop");
    wait_body(&home, "Frágil", "antes. depois");
    app.tab_to("Tentar de novo");
    app.enter();
    wait_for("the window to close", || app.exited().then_some(()));
}

#[test]
fn conflito_de_revisao_oferece_escolha_sem_descartar_texto() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "Disputada");
    app.type_text("base. ");
    wait_body(&home, "Disputada", "base.");
    app.wait_saved();
    home.sql()
        .execute_batch("UPDATE note SET body = 'escrito por fora', revision = revision + 1")
        .expect("other writer");
    app.type_text("meu");
    app.wait_text("#conflict", "nenhuma das opções apaga texto");
    assert_eq!(app.editor_text(), "base. meu");
    app.screenshot("13-conflito");
    app.tab_to("Usar o meu texto e guardar o outro em uma nota nova");
    app.enter();
    app.wait_saved();
    wait_body(&home, "Disputada", "base. meu");
    assert_eq!(body(&home, "Disputada (versão anterior)"), "escrito por fora");
    app.close();
}

#[test]
fn colar_uma_imagem() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "Figura");
    app.type_text("Gráfico:\n\n");
    assert_eq!(app.frame().eval(PASTE), json!(true));
    wait_body(&home, "Figura", "![](attachment:");
    app.control('e');
    app.wait_frame(IMAGE_SHOWN);
    app.screenshot("05-imagem");
    app.close();

    let mut app = App::ready(&home);
    app.open_space("ML");
    app.open_note("Figura");
    app.control('e');
    app.wait_frame(IMAGE_SHOWN);
    app.close();
}

#[test]
fn a_imagem_aparece_quando_o_editor_carrega_depois_da_nota() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "Figura");
    assert_eq!(app.frame().eval(PASTE), json!(true));
    wait_body(&home, "Figura", "![](attachment:");
    app.wait_saved();

    app.frame()
        .eval("window.before = true; setTimeout(() => location.reload()); true");
    app.wait_frame("window.before === undefined && document.querySelector('.cm-content')?.innerText.includes('attachment:') === true");
    app.wait_editor();
    app.control('e');
    app.wait_frame(IMAGE_SHOWN);
    app.close();
}

#[test]
fn soltar_um_arquivo_de_imagem_no_editor() {
    let _serial = serial();
    let home = Home::new();
    let file = home.path().join("solta.png");
    let png = base64::Engine::decode(
        &base64::prelude::BASE64_STANDARD,
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
    )
    .expect("png");
    std::fs::write(&file, png).expect("file");
    let mut app = study_with_note(&home, "ML", "Solta");
    let painted = "new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))";
    assert_eq!(app.page.eval(painted), json!(true));
    assert_eq!(app.frame().eval(painted), json!(true));
    let at = app
        .page
        .eval("(r => [r.x + 40, r.y + 20])(document.getElementById('editor-frame').getBoundingClientRect())");
    let (x, y): (Value, Value) = (at[0].clone(), at[1].clone());
    let data = json!({ "items": [], "files": [file.display().to_string()], "dragOperationsMask": 1 });
    // A frame that has just appeared may not be hit-testable yet, so the gesture is repeated.
    let mut attempts = 0;
    wait_for("the dropped image", || {
        if attempts % 20 == 0 {
            for kind in ["dragEnter", "dragOver", "drop"] {
                let params = json!({ "type": kind, "x": x, "y": y, "data": data });
                app.page.call("Input.dispatchDragEvent", params);
            }
        }
        attempts += 1;
        body(&home, "Solta").contains("![](attachment:").then_some(())
    });
    assert_eq!(
        home.text("SELECT file_name FROM attachment").as_deref(),
        Some("solta.png")
    );
    app.close();
}

#[test]
fn seguir_uma_ligacao() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "B");
    app.back_to_space();
    app.create_note("A");
    app.type_text("Ver [[B]]");
    wait_body(&home, "A", "[[B]]");
    app.control_enter();
    app.wait("document.getElementById('note-title')?.value === 'B'");
    app.wait_text("#backlinks", "A");
    app.screenshot("06-citada-por");
    app.close();
}

#[test]
fn ligacao_para_outro_espaco() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "Francês", "Segredo");
    app.control('1');
    app.wait("document.activeElement?.id === 'new-space'");
    app.create_space("ML");
    app.open_space("ML");
    app.create_note("A");
    app.type_text("Ver [[Segredo]]");
    wait_body(&home, "A", "[[Segredo]]");
    app.wait_frame("document.querySelector('.cm-content .sb-missing') !== null");
    app.control_enter();
    app.wait_text("[role=status].alert", "Nota não encontrada: “Segredo”");
    assert_eq!(app.page.eval("document.getElementById('note-title').value"), json!("A"));
    assert!(!app.text("body").contains("Francês"));
    app.screenshot("07-ligacao-nao-encontrada");
    app.control('e');
    app.wait_frame("document.querySelector('.sb-preview a.sb-missing') !== null");
    app.close();
}

#[test]
fn localizar_por_parte_do_titulo() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "Outro", "Regressão em outro estudo");
    app.control('1');
    app.wait("document.activeElement?.id === 'new-space'");
    app.create_space("ML");
    app.open_space("ML");
    for title in ["Regressão linear", "Regressão logística", "Árvores"] {
        app.create_note(title);
        app.back_to_space();
    }
    app.control('p');
    app.wait("document.activeElement?.id === 'quick-open'");
    app.type_text("regres");
    app.wait("document.querySelectorAll('#found li').length === 2");
    let found = app.text("#found");
    assert!(
        found.contains("Regressão linear") && found.contains("Regressão logística"),
        "{found}"
    );
    app.screenshot("08-localizar");
    app.escape();
    app.wait("document.querySelector('.overlay') === null");
    app.close();
}

#[test]
fn nota_criada_por_ferramenta_em_notes() {
    let _serial = serial();
    let home = Home::new();
    {
        let layout = Layout::new(home.path().to_owned());
        let services = compose(&layout, FileLog::new(layout.logs.clone(), 1024, 2))
            .unwrap_or_else(|failure| panic!("{}", failure.message));
        let space = services.spaces().create(SpaceKind::Study, "ML").expect("space");
        let draft = NoteDraft {
            title: "Aula de 26/12",
            body: "Resumo gerado.",
            tags: &["aula"],
        };
        services.notes().create_by_tool(space.id, draft).expect("tool note");
    }
    let mut app = App::ready(&home);
    app.open_space("ML");
    app.wait_text("#notes", "criada por ferramenta");
    app.screenshot("09-ferramenta");
    app.tab_to("Aula de 26/12");
    app.enter();
    app.wait_editor();
    app.wait_text("#author", "criada por ferramenta");
    app.close();
}

#[test]
fn modelos_lixeira_ligacoes_exportacao_e_arquivo_pelo_teclado() {
    let _serial = serial();
    let home = Home::new();
    let folder = tempfile::tempdir().expect("export folder");
    let destination = folder.path().join("saida");
    let mut app = study_with_note(&home, "Estatística", "Outra");
    app.control('1');
    app.wait("document.activeElement?.id === 'new-space'");
    app.create_space("ML");
    app.open_space("ML");

    app.tab_to("Modelo");
    app.page.eval(
        "document.getElementById('template').value = 'my-notes'; \
         document.getElementById('template').dispatchEvent(new Event('change', { bubbles: true }))",
    );
    app.back_tab();
    app.create_note("Aula 1");
    assert!(app.editor_text().contains("## Ideias principais"));
    app.tab_to("Salvar como modelo");
    app.enter();
    app.wait_text("[role=status].alert", "Modelo “Aula 1” salvo");
    app.tab_to("Mover para a lixeira");
    app.enter();
    app.wait_text("#trash", "Lixeira (1)");
    app.wait_text("#templates", "(1)");

    app.tab_to("Lixeira (1)");
    app.enter();
    app.tab_to("Restaurar");
    app.enter();
    app.wait_text("#notes", "Aula 1");

    app.tab_to("Ligações com outros espaços (0)");
    app.enter();
    app.tab_to("Ligar");
    app.enter();
    app.wait_text("#links", "(1)");
    app.wait_text("#links", "Estatística");
    app.tab_to("Desligar");
    app.enter();
    app.wait_text("#links", "(0)");

    app.tab_to("Exportar para Markdown");
    app.enter();
    app.tab_to("Pasta de destino");
    app.page.eval("document.activeElement.select()");
    app.type_text(&destination.display().to_string());
    app.tab_to("Exportar");
    app.enter();
    app.wait_text("[role=status].alert", "1 nota(s)");
    assert!(destination.join("Aula 1.md").is_file());
    assert!(!destination.join("Outra.md").exists());
    std::fs::write(destination.join("Aula 1.md"), "meu arquivo").expect("edit");
    app.enter();
    app.wait_text("#export", "seriam substituídos");
    assert_eq!(
        std::fs::read_to_string(destination.join("Aula 1.md")).expect("kept"),
        "meu arquivo"
    );
    app.screenshot("14-exportar");
    app.tab_to("Substituir arquivos");
    app.enter();
    app.wait_text("[role=status].alert", "1 nota(s)");
    assert_ne!(
        std::fs::read_to_string(destination.join("Aula 1.md")).expect("written"),
        "meu arquivo"
    );

    app.tab_to("Renomear ou arquivar");
    app.enter();
    app.tab_to("Arquivar");
    app.enter();
    app.wait_text(".page", "Arquivados (1)");
    app.tab_to("Arquivados (1)");
    app.enter();
    app.screenshot("15-arquivados");
    app.tab_to("Reativar");
    app.enter();
    app.wait_text("#spaces", "ML");
    app.close();
}

#[test]
fn editor_isolado_da_janela_e_sem_rede() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "Isolada");
    let frame = app.frame();
    let probe = "(async () => {
        let parentReadable = true;
        try { void window.parent.document.body; } catch { parentReadable = false; }
        let fetched = true;
        try { await fetch('https://exemplo.test/'); } catch { fetched = false; }
        const script = document.createElement('script');
        script.textContent = 'window.injected = true';
        document.body.append(script);
        return [location.origin, parentReadable, fetched, window.injected === true].join(' ');
    })()";
    assert_eq!(frame.eval(probe), json!("http://editor.localhost false false false"));
    app.close();
}

#[test]
fn fechar_a_localizacao_devolve_o_foco_ao_editor() {
    let _serial = serial();
    let home = Home::new();
    let mut app = study_with_note(&home, "ML", "Foco");
    app.control('p');
    app.wait("document.activeElement?.id === 'quick-open'");
    app.escape();
    app.wait("document.querySelector('.overlay') === null");
    app.wait_editor();
    app.type_text("continua aqui");
    wait_body(&home, "Foco", "continua aqui");
    app.close();
}
