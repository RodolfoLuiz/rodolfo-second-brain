use std::process::Command;
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::harness::{App, Home, serial, wait_for};

const SENTINEL: &str = "SENTINELA-7f3a";

#[test]
fn tela_inicial() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    for selector in ["body", "nav", "main"] {
        let color = app.page.eval(&format!(
            "(function paint(e) {{ const c = getComputedStyle(e).backgroundColor; \
             return c === 'rgba(0, 0, 0, 0)' ? paint(e.parentElement) : c; }})(document.querySelector('{selector}'))"
        ));
        assert_eq!(color, json!("rgb(255, 255, 255)"), "{selector}");
    }
    let panels = app
        .page
        .eval("[...document.querySelector('.app').children].map(e => e.tagName).join(',')");
    assert_eq!(panels, json!("NAV,MAIN"));
    assert_eq!(app.page.eval("document.querySelector('iframe').hidden"), json!(true));
    assert_eq!(
        app.page
            .eval("[...document.querySelectorAll('nav button')].map(e => e.innerText).join(',')"),
        json!("Estudos,Projetos,Revisão,Busca,Configurações")
    );
    app.screenshot("00-inicial");
    app.close();
}

#[test]
fn modulos_e_estados_vazios_pelo_teclado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    app.control('2');
    app.wait_text("h1", "Projetos");
    app.control('3');
    app.wait_text(".page", "Nenhum estudo ainda");
    app.screenshot("20-revisao");
    app.control('4');
    app.wait_text("h1", "Busca");
    app.wait_text(".page", "Crie um estudo ou projeto para ter onde buscar.");
    app.screenshot("21-busca");
    app.control('5');
    app.wait_text("h1", "Configurações");
    app.wait_text(".page", "Ctrl+Enter");
    app.wait("document.activeElement?.id === 'text-size'");
    app.page.eval(
        "const s = document.getElementById('text-size'); s.value = '18'; \
         s.dispatchEvent(new Event('change', { bubbles: true }))",
    );
    wait_for("the setting", || {
        (home.text("SELECT value FROM setting WHERE key = 'editor.text_size'")? == "18").then_some(())
    });
    app.screenshot("22-configuracoes");
    app.control('1');
    app.wait_text("h1", "Estudos");
    app.close();
    assert!(
        home.text("SELECT value FROM setting WHERE key = 'window.size'")
            .is_some()
    );
}

pub fn window_state(script: &str, pid: u32) -> String {
    let code = format!(
        "Add-Type 'using System;using System.Runtime.InteropServices;public static class W{{\
         [DllImport(\"user32.dll\")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);\
         [DllImport(\"user32.dll\",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindowEx(IntPtr p,IntPtr a,string c,string t);\
         [DllImport(\"user32.dll\")]public static extern bool IsIconic(IntPtr h);\
         [DllImport(\"user32.dll\")]public static extern IntPtr GetForegroundWindow();\
         [DllImport(\"user32.dll\")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);}}';\
         $h = [IntPtr]::Zero; do {{ $h = [W]::FindWindowEx(0, $h, 'Window Class', 'rodolfo-second-brain'); $of = 0; \
         $null = [W]::GetWindowThreadProcessId($h, [ref]$of) }} while ($h -ne 0 -and $of -ne {pid}); {script}"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &code])
        .output()
        .expect("powershell");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn abrir_o_app_duas_vezes() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    let pid = app.pid();
    let state = "$owner = 0; $null = [W]::GetWindowThreadProcessId([W]::GetForegroundWindow(), [ref]$owner); \
                 \"$([W]::IsIconic($h)) $owner\"";
    let expected = format!("False {pid}");
    let mut seen = String::new();
    // Windows may refuse the foreground while someone is typing elsewhere; a user would launch again.
    for _ in 0..3 {
        window_state("$null = [W]::PostMessage($h, 0x112, 0xF020, 0)", pid);
        wait_for("the window to be minimized", || {
            window_state(state, pid).starts_with("True").then_some(())
        });
        let mut second = home.command().spawn().expect("second instance");
        let status = wait_for("the second instance to leave", || second.try_wait().expect("wait"));
        assert!(status.success());
        for _ in 0..8 {
            seen = window_state(state, pid);
            if seen == expected {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        if seen == expected {
            break;
        }
    }
    assert_eq!(
        seen, expected,
        "minimized and foreground process after the second launch"
    );
    assert!(!app.exited());
    assert!(home.logs().contains("app.second_instance ok"));
    assert_eq!(home.logs().matches("app.start ok").count(), 1);
    app.close();
}

#[test]
fn falha_ao_processar_uma_nota() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    app.create_space(&format!("Estudo {SENTINEL}"));
    app.open_space(&format!("Estudo {SENTINEL}"));
    app.create_note(&format!("Título {SENTINEL}"));
    home.sql()
        .execute_batch(&format!(
            "CREATE TRIGGER fail BEFORE UPDATE ON note BEGIN SELECT RAISE(ABORT, '{SENTINEL}'); END"
        ))
        .expect("trigger");
    app.type_text(&format!("Corpo {SENTINEL}"));
    app.wait_text("#status", "Não salvo");
    let id = home.text("SELECT id FROM note").expect("note");
    let logs = home.logs();
    assert!(logs.contains(&format!("note.save note={id} storage")), "{logs}");
    assert!(!logs.contains("SENTINELA"), "{logs}");
    home.sql().execute_batch("DROP TRIGGER fail").expect("drop");
    app.wait_saved();
    app.close();
}

#[test]
fn conversao_com_falha() {
    let _serial = serial();
    let home = Home::new();
    std::fs::create_dir_all(home.path().join("data")).expect("data");
    home.sql()
        .execute_batch("CREATE TABLE space (old TEXT); INSERT INTO space VALUES ('dado anterior');")
        .expect("old data");
    let mut app = App::launch(&home);
    app.wait_text("main", "continuam intactos");
    assert!(!app.text("main").contains("CREATE TABLE"));
    let shown = app.text("main");
    let copy = shown
        .split("há uma cópia em ")
        .nth(1)
        .and_then(|rest| rest.split_once(".bak"));
    let copy = format!("{}.bak", copy.expect("the copy path is shown").0);
    let kept = rusqlite::Connection::open(&copy).expect("copy");
    let value: String = kept
        .query_row("SELECT old FROM space", [], |row| row.get(0))
        .expect("copied data");
    assert_eq!(value, "dado anterior");
    app.screenshot("30-falha-na-conversao");
    app.close();
    assert_eq!(home.text("SELECT old FROM space").as_deref(), Some("dado anterior"));
    assert!(home.logs().contains("database.open migration_failed"));
}

#[test]
fn tela_de_versao_mais_nova_nao_altera_os_dados() {
    let _serial = serial();
    let home = Home::new();
    std::fs::create_dir_all(home.path().join("data")).expect("data");
    home.sql()
        .execute_batch("CREATE TABLE future (n INTEGER); PRAGMA user_version = 999;")
        .expect("future data");
    let before = std::fs::read(home.database()).expect("database");
    let mut app = App::launch(&home);
    app.wait_text("main", "versão mais nova");
    app.screenshot("31-versao-mais-nova");
    thread::sleep(Duration::from_millis(300));
    app.close();
    assert_eq!(std::fs::read(home.database()).expect("database"), before);
}

#[test]
fn janela_no_tamanho_minimo_nao_corta_o_conteudo() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    app.create_space("Estatística aplicada à inferência causal em experimentos online de longa duração");
    app.create_space("ML");
    app.open_space("ML");
    app.page.call(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": 720, "height": 480, "deviceScaleFactor": 1, "mobile": false }),
    );
    app.page
        .eval("document.querySelectorAll('details').forEach(d => d.open = true)");
    let overflow = app
        .page
        .eval("(p => p.scrollWidth - p.clientWidth)(document.querySelector('.page'))");
    assert_eq!(overflow, json!(0));
    app.screenshot("18-espaco-aberto-minimo");
    app.close();
}

#[test]
fn only_one_window_suite_runs_at_a_time_on_the_machine() {
    let _serial = serial();
    assert!(crate::harness::window_lock().try_lock().is_err());
}

// A minimized window gets no animation frames. Script clicks, unlike debugger keys, force none.
#[test]
fn o_app_minimizado_continua_abrindo_notas_e_livros() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    let pid = app.pid();
    app.create_space("ML");
    app.open_space("ML");
    app.create_note("Primeira");
    app.back_to_space();
    window_state("$null = [W]::PostMessage($h, 0x112, 0xF020, 0)", pid);
    app.wait("document.visibilityState === 'hidden'");
    for round in 0..3 {
        app.page
            .eval("[...document.querySelectorAll('button')].find(b => b.innerText.trim() === 'Primeira').click()");
        app.wait("document.activeElement?.id === 'editor-frame'");
        app.wait_frame("document.querySelector('.cm-content') !== null");
        app.frame().eval("document.execCommand('insertText', false, 'x')");
        wait_for("the note to be written", || {
            (home.text("SELECT body FROM note")?.len() == round + 1).then_some(())
        });
        app.page
            .eval("[...document.querySelectorAll('nav button')].find(b => b.innerText === 'Estudos').click()");
        app.wait("document.getElementById('spaces') !== null");
        app.page
            .eval("[...document.querySelectorAll('#spaces button')].find(b => b.innerText.includes('ML')).click()");
        app.wait("document.getElementById('books') !== null");
    }
    window_state("$null = [W]::PostMessage($h, 0x112, 0xF060, 0)", pid);
    wait_for("the window to close", || app.exited().then_some(()));
}
