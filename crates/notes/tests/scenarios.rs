#![cfg(test)]

mod common;

use common::{PNG, World};
use notes::{Author, BuiltinTemplate, NoteDraft, NoteEdit, NoteError, TemplateRef};
use time::UtcOffset;

#[test]
fn criar_uma_nota() {
    let world = World::default();
    let ml = world.study("ML");
    let french = world.study("Francês");

    let note = world.note(ml, "Regressão", "texto");

    assert_eq!((note.space, note.author, note.revision), (ml, Author::User, 1));
    assert_eq!(world.open(note.id), note);
    assert_eq!(world.notes().list(ml).expect("list"), vec![note.summary()]);
    assert_eq!(world.notes().list(french).expect("list"), Vec::new());
}

#[test]
fn formula_preservada_como_texto() {
    let world = World::default();
    let body =
        "A perda é $\\frac{1}{n}\\sum_i (y_i - \\hat y_i)^2$.\r\n\r\n$$\nx^\\top x\n$$\n\n| a | b |\n|---|---|\n";

    let note = world.note(world.study("ML"), "Perda", body);

    assert_eq!(world.open(note.id).body.as_str(), body);
    assert!(world.links(note.id).is_empty());
}

#[test]
fn seguir_uma_ligacao_no_dominio() {
    let world = World::default();
    let ml = world.study("ML");
    let b = world.note(ml, "B", "");

    let a = world.note(ml, "A", "ver [[B]]");

    assert_eq!(world.targets(a.id), vec![Some(b.id)]);
    assert_eq!(world.citing(b.id), vec![a.id]);
}

#[test]
fn ligacao_para_outro_espaco_no_dominio() {
    let world = World::default();
    let ml = world.study("ML");
    let french = world.study("Francês");
    let secret = world.note(french, "Segredo", "");

    let a = world.note(ml, "A", "[[Segredo]] e [[Inexistente]]");

    let links = world.links(a.id);
    assert_eq!(links.len(), 2);
    assert!(links.iter().all(|link| link.target.is_none()), "{links:?}");
    assert_eq!(world.citing(secret.id), Vec::new());
}

#[test]
fn renomear_nota_citada() {
    let world = World::default();
    let ml = world.study("ML");
    let b = world.note(ml, "Gradiente", "");
    let a = world.note(ml, "A", "ver [[Gradiente]]");

    world.rename(b.id, "Descida do gradiente");

    assert_eq!(world.targets(a.id), vec![Some(b.id)]);
    assert_eq!(world.citing(b.id), vec![a.id]);
    assert_eq!(world.open(a.id).body.as_str(), "ver [[Gradiente]]");
    assert_eq!(world.open(a.id).revision, 1);
}

#[test]
fn nota_de_aula_a_partir_de_modelo() {
    let world = World::default();
    world.clock.set_offset(UtcOffset::from_hms(-3, 0, 0).expect("offset"));
    let ml = world.study("ML");
    let template = TemplateRef::Builtin(BuiltinTemplate::MyNotes);

    let note = world
        .notes()
        .create_from_template(ml, "Aula 1", template)
        .expect("create");

    assert_eq!(
        note.body.as_str(),
        "# Aula 1\nData: 2026-03-09\n\n## Ideias principais (com as minhas palavras)\n\n## Fórmulas e código\n\n\
         ## O que não entendi\n\n## Quero lembrar disto (vira card)\n"
    );
    assert_eq!(note.title.as_str(), "Aula 1");
}

#[test]
fn localizar_por_parte_do_titulo_no_dominio() {
    let world = World::default();
    let ml = world.study("ML");
    let other = world.study("Estatística");
    let linear = world.note(ml, "Regressão linear", "");
    let logistic = world.note(ml, "REGRESSÃO logística", "");
    world.note(ml, "Árvores", "regressão no corpo");
    world.note(other, "Regressão alheia", "");

    assert_eq!(world.found(ml, "regres"), vec![linear.id, logistic.id]);
}

#[test]
fn recuperar_uma_nota() {
    let world = World::default();
    let ml = world.study("ML");
    let b = world.note(ml, "B", "");
    let draft = NoteDraft {
        title: "A",
        body: "[[B]]",
        tags: &["prova"],
    };
    let a = world.notes().create(ml, draft).expect("create");

    world.notes().trash(a.id).expect("trash");
    assert_eq!(world.notes().open(a.id), Err(NoteError::NotFound));
    assert_eq!(world.citing(b.id), Vec::new());
    world.days(29);
    let restored = world.notes().restore(a.id).expect("restore");

    assert_eq!(
        (restored.space, &restored.body, &restored.tags, restored.updated_at),
        (ml, &a.body, &a.tags, a.updated_at)
    );
    assert_eq!(world.targets(a.id), vec![Some(b.id)]);
    assert_eq!(world.citing(b.id), vec![a.id]);
}

#[test]
fn nota_criada_por_ferramenta_no_dominio() {
    let world = World::default();
    let ml = world.study("ML");
    let draft = NoteDraft {
        title: "Aula",
        body: "resumo",
        tags: &[],
    };

    let note = world.notes().create_by_tool(ml, draft).expect("create");

    assert_eq!(world.open(note.id).author, Author::Tool);
}

#[test]
fn alterar_nota_do_usuario() {
    let world = World::default();
    let ml = world.study("ML");
    let note = world.note(ml, "Minha", "meu texto");
    let edit = NoteEdit {
        body: Some("outro"),
        ..NoteEdit::default()
    };

    let refused = world.notes().update_by_tool(ml, note.id, note.revision, edit);

    assert_eq!(refused, Err(NoteError::NotEditableByTool));
    assert_eq!(world.open(note.id), note);
}

#[test]
fn imagem_anexada_continua_na_nota() {
    let world = World::default();
    let note = world.note(world.study("ML"), "Gráficos", "");

    let attachment = world.notes().attach_image(note.id, "curva.png", PNG).expect("attach");
    world.write(note.id, &notes::attachment_reference(attachment.sha256));

    let (kind, bytes) = world.notes().image(note.id, attachment.sha256).expect("image");
    assert_eq!((kind, bytes.as_slice()), (notes::ImageType::Png, PNG));
}
