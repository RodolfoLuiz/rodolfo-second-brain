use cards::{Activation, Cause, Level, ModelRepository, ModelVersion, Rating, Scheduler};

use crate::cards::Seed;
use crate::harness::{App, Home, serial};

// Each card is answered three times, a second apart, which scores two reviews.
fn studied(seed: &Seed, cards: usize) -> kernel::SpaceId {
    let french = seed.study("Francês");
    let ids: Vec<_> = (0..cards)
        .map(|number| seed.basic(french, &format!("mot {number}"), "palavra"))
        .collect();
    for rating in [Rating::Again, Rating::Again, Rating::Good] {
        for &card in &ids {
            seed.answer(french, card, rating);
            seed.pass(time::Duration::SECOND);
        }
        seed.pass(time::Duration::minutes(11));
    }
    french
}

fn open_memory(app: &mut App) {
    app.open_space("Francês");
    app.tab_to("Modelo de memória");
    app.enter();
    app.wait_text("h1", "Modelo de memória de Francês");
}

fn retention(home: &Home) -> f64 {
    let sql = "SELECT coalesce((SELECT retention FROM study_option), 0.9)";
    home.sql().query_row(sql, [], |row| row.get(0)).expect("retention")
}

fn count(home: &Home, sql: &str) -> i64 {
    home.sql().query_row(sql, [], |row| row.get(0)).expect("count")
}

#[test]
fn poucas_revisoes() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 1);
        studied(&seed, 37);
    }
    let mut app = App::ready(&home);
    open_memory(&mut app);
    app.wait_text("#model-current", "Modelo padrão");
    app.wait_text("#model-missing", "Faltam 426 revisões");
    app.wait_text("#model-missing", "milhares");
    app.wait_text("#model-evaluations", "Nenhuma avaliação");
    app.screenshot("40-modelo");

    app.wait("document.getElementById('model-automatic').checked");
    app.page.eval("document.getElementById('model-automatic').focus()");
    app.key(" ", "Space", 32, " ");
    app.wait("!document.getElementById('model-automatic').checked");
    app.wait_text("#model-current", "fixado em");
    assert_eq!(count(&home, "SELECT automatic FROM model_option"), 0);

    app.screenshot("41-modelo-fixado");
    app.escape();
    app.wait_text("h1", "Francês");
    assert_eq!(count(&home, "SELECT count(*) FROM model_evaluation"), 0);
    app.close();
}

#[test]
fn sugestao_de_retencao() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 20);
        studied(&seed, 60);
    }
    let mut app = App::ready(&home);
    open_memory(&mut app);
    app.tab_to("Estimar a carga");
    app.enter();
    app.wait("document.querySelectorAll('#retention-options tbody tr').length >= 3");
    app.wait_text("#retention-options", "min");
    assert_eq!(retention(&home), 0.9);
    app.screenshot("42-retencao");

    app.tab_to("Usar 85%");
    app.enter();
    app.wait_text("#retention-confirm", "de 90% para 85%");
    assert_eq!(retention(&home), 0.9);
    app.screenshot("43-retencao-confirmar");
    app.escape();
    app.wait("!document.getElementById('retention-confirm')");
    app.wait_text("h1", "Modelo de memória de Francês");
    assert_eq!(retention(&home), 0.9);

    app.tab_to("Usar 85%");
    app.enter();
    app.tab_to("Mudar para 85%");
    app.enter();
    app.wait_text("#retention-current", "Hoje: 85%");
    assert_eq!(retention(&home), 0.85);
    app.close();
}

#[test]
fn voltar_a_uma_versao_pelo_teclado() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 1);
        let french = studied(&seed, 3);
        let model = adapter_fsrs::FsrsScheduler.default_model();
        let previous = ModelVersion {
            level: Level::Default,
            model: model.clone(),
        };
        let mut version = ModelVersion {
            level: Level::Study,
            model,
        };
        version.model.id = "fsrs-7/estudo/um".parse().expect("id");
        version.model.parameters[0] *= 2.0;
        let activation = Activation {
            space: french,
            at: time::OffsetDateTime::now_utc(),
            cause: Cause::Evaluation,
            version,
            previous,
        };
        seed.models().activate(&activation).expect("activation");
    }
    let mut app = App::ready(&home);
    open_memory(&mut app);
    app.wait_text("#model-current", "Modelo próprio do estudo");

    app.tab_to("Voltar a esta versão: Modelo padrão");
    app.enter();

    app.wait_text("#model-current", "reativado por você");
    app.wait_text("#model-current", "Modelo padrão");
    let restored = "SELECT count(*) FROM model_activation WHERE cause = 'restored'";
    assert_eq!(count(&home, restored), 1);
    assert_eq!(
        count(
            &home,
            "SELECT count(*) FROM card_state WHERE model_id = 'fsrs-7/estudo/um'"
        ),
        0
    );
    app.screenshot("44-modelo-reativado");
    app.close();
}
