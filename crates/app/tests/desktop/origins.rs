use cards::{CardContent, Rating};
use kernel::{Cfi, Sha256, SourceRef, SpaceId};
use serde_json::json;

use crate::books::TITLE;
use crate::cards::{Seed, count, wait_focus};
use crate::harness::{App, Home, serial, wait_for};
use crate::reader::{LAST, mark_last_phrase, ml_with_novel, wait_annotations};
use crate::reading::{open_library, relaunch, select, wait_on_screen, wait_opened};

fn open_cards(app: &mut App, study: &str, total: usize) {
    app.control('1');
    app.open_space(study);
    app.tab_to(&format!("Cards ({total})"));
    app.enter();
    app.wait_text("h1", &format!("Cards de {study}"));
}

fn card_from(seed: &Seed, space: SpaceId, front: &str, source: SourceRef) {
    let content = CardContent::Basic {
        front: front.to_owned(),
        back: "resposta".to_owned(),
    };
    let card = seed
        .cards(|cards| cards.create(space, content, Some(source)))
        .expect("card")
        .id;
    seed.answer(space, card, Rating::Good);
}

fn schedule(home: &Home) -> (i64, Option<String>) {
    let states = home.text("SELECT group_concat(due_at, ',') FROM card_state");
    (count(home, "SELECT count(*) FROM review_log"), states)
}

#[test]
fn do_card_ao_trecho_do_livro_e_origem_de_livro_removido() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    mark_last_phrase(&mut app);
    select(&mut app, LAST);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    app.close();

    let cfi: Cfi = home
        .text("SELECT cfi FROM annotation")
        .expect("cfi")
        .parse()
        .expect("cfi");
    let book: Sha256 = home
        .text("SELECT book_sha256 FROM annotation")
        .expect("book")
        .parse()
        .expect("hash");
    {
        let seed = Seed::days_ago(&home, 0);
        card_from(
            &seed,
            seed.space_named("ML"),
            "O que a convexidade garante?",
            SourceRef::epub_excerpt(book, cfi),
        );
    }
    home.sql()
        .execute("UPDATE study_book SET position = NULL", [])
        .expect("rewind");
    let before = schedule(&home);

    let mut app = relaunch(&home);
    open_cards(&mut app, "ML", 1);
    let link = format!("Abrir a origem de O que a convexidade garante?: trecho de “{TITLE}”");
    app.tab_to(&link);
    app.screenshot("52-card-com-origem");
    app.enter();
    wait_opened(&mut app);
    wait_on_screen(&app, LAST);
    app.screenshot("53-trecho-de-origem");

    open_library(&mut app, "ML");
    app.tab_to(&format!("Remover {TITLE} do estudo"));
    app.enter();
    app.wait("document.getElementById('confirm-book') !== null");
    app.tab_to("Remover livro");
    app.enter();
    app.wait("document.getElementById('confirm-book') === null");
    wait_for("the book to leave the study", || {
        (count(&home, "SELECT count(*) FROM study_book") == 0).then_some(())
    });

    open_cards(&mut app, "ML", 1);
    app.wait_text("#card-list", "Origem: livro");
    app.wait_text("#card-list", "origem excluída");
    assert_eq!(
        app.page
            .eval("document.querySelector('#card-list .origin button') === null"),
        json!(true)
    );
    app.screenshot("54-origem-excluida");
    assert_eq!(schedule(&home), before);
    assert_eq!(count(&home, "SELECT count(*) FROM card WHERE deleted_at IS NULL"), 1);
    app.close();
}

#[test]
fn origem_alterada() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 90);
        let study = seed.study("ML");
        let note = seed.note(study, "Gradiente", "O gradiente aponta para a maior subida.");
        card_from(&seed, study, "Para onde aponta?", SourceRef::note(note));
    }
    let before = schedule(&home);
    let mut app = App::ready(&home);
    open_cards(&mut app, "ML", 1);
    app.wait_text("#card-list", "Origem: nota “Gradiente”");
    assert!(!app.text("#card-list").contains("origem alterada"));

    app.tab_to("Abrir a origem de Para onde aponta?: nota “Gradiente”");
    app.enter();
    app.wait("document.getElementById('note-title')?.value === 'Gradiente'");
    app.wait_editor();
    app.type_text("Mudei. ");
    wait_for("the note on disk", || {
        home.text("SELECT body FROM note")?.contains("Mudei.").then_some(())
    });
    app.wait_saved();

    open_cards(&mut app, "ML", 1);
    app.wait_text("#card-list", "origem alterada");
    app.screenshot("55-origem-alterada");
    assert_eq!(
        app.page.eval("document.getElementById('review').disabled"),
        json!(false)
    );
    assert_eq!(schedule(&home), before);
    assert_eq!(
        count(
            &home,
            "SELECT count(*) FROM card WHERE suspended = 0 AND deleted_at IS NULL"
        ),
        1
    );

    app.tab_to("Abrir a origem de Para onde aponta?: nota “Gradiente”");
    app.enter();
    app.wait_editor();
    app.tab_to("Mover para a lixeira");
    app.enter();
    wait_for("the note in the trash", || {
        (count(&home, "SELECT count(*) FROM note WHERE deleted_at IS NOT NULL") == 1).then_some(())
    });
    open_cards(&mut app, "ML", 1);
    app.wait_text("#card-list", "origem excluída");
    assert_eq!(schedule(&home), before);
    app.close();
}

fn front(app: &mut App) -> String {
    let value = app.page.eval("document.getElementById('card-front').value");
    value.as_str().unwrap_or_default().to_owned()
}

fn edit_card(app: &mut App, name: &str) {
    app.tab_to(&format!("Editar card: {name}"));
    app.enter();
    wait_focus(app, "card-front");
}

#[test]
fn esc_no_formulario_pede_confirmacao_se_houver_mudanca() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let study = seed.study("ML");
        seed.basic(study, "Primeiro", "um");
        seed.basic(study, "Segundo", "dois");
    }
    let mut app = App::ready(&home);
    open_cards(&mut app, "ML", 2);

    edit_card(&mut app, "Primeiro");
    app.escape();
    app.wait("document.querySelector('#card-form h2').innerText === 'Novo card'");
    assert_eq!(
        app.page.eval("document.getElementById('discard-changes') === null"),
        json!(true)
    );

    edit_card(&mut app, "Primeiro");
    app.type_text(" mudado");
    let typed = front(&mut app);
    app.escape();
    wait_focus(&mut app, "keep-editing");
    app.screenshot("56-descartar-alteracoes");
    app.escape();
    app.wait("document.getElementById('discard-changes') === null");
    wait_focus(&mut app, "card-front");
    assert_eq!(front(&mut app), typed);

    app.tab_to("Editar card: Segundo");
    app.enter();
    wait_focus(&mut app, "keep-editing");
    app.enter();
    wait_focus(&mut app, "card-front");
    assert_eq!(front(&mut app), typed);

    app.escape();
    wait_focus(&mut app, "keep-editing");
    app.tab_to("Descartar");
    app.enter();
    app.wait("document.querySelector('#card-form h2').innerText === 'Novo card'");
    assert_eq!(count(&home, "SELECT count(*) FROM card WHERE revision = 1"), 2);
    app.close();
}
