use std::path::Path;

use adapter_sqlite::Database;
use brain::{Chunk, ChunkIndex, ModelName};
use kernel::{ChunkId, IdGenerator, Sha256, SourceRef};
use tempfile::TempDir;
use testkit::SequentialIds;

use crate::backup::{fill, open_backup, press};
use crate::cards::Seed;
use crate::harness::{App, Home, serial, wait_for};
use crate::search::{ask, open_search};

const CHUNKS: usize = 40;

struct Indexed {
    home: Home,
    model: TempDir,
}

impl Indexed {
    fn new() -> Self {
        let home = Home::new();
        let seed = Seed::days_ago(&home, 0);
        let study = seed.study("ML");
        let note = seed.note(study, "Gradiente", "O gradiente desce.");
        let source = SourceRef::Note { note };
        let ids = SequentialIds::default();
        let chunks: Vec<Chunk> = (0..CHUNKS)
            .map(|number| Chunk {
                id: ChunkId::from(ids.next_id()),
                space: study,
                source: source.clone(),
                hash: Sha256::from_bytes([number as u8; 32]),
                title: "Gradiente".to_owned(),
                headings: Vec::new(),
                body: format!("trecho {number}"),
            })
            .collect();
        drop(seed);
        let database = Database::open(&home.database()).expect("database");
        database.brain().replace(study, &source, &chunks).expect("chunks");
        Self {
            home,
            model: tempfile::tempdir().expect("model"),
        }
    }

    fn folder(&self) -> &Path {
        self.model.path()
    }

    fn install(&self, name: &str) {
        std::fs::write(self.folder().join("installed"), name).expect("model");
    }

    fn allow(&self, batches: usize) {
        std::fs::write(self.folder().join("allow"), batches.to_string()).expect("allow");
    }

    fn launch(&self) -> App {
        let mut command = self.home.command();
        command.env("BRAIN_TEST_EMBEDDER", self.folder());
        let mut app = App::spawn(&self.home, command);
        app.wait("document.activeElement?.tagName === 'INPUT'");
        app
    }

    fn done(&self, model: &str) -> usize {
        let database = Database::open(&self.home.database()).expect("database");
        let model = ModelName(model.to_owned());
        let spaces = database.spaces();
        let spaces = spaces::SpaceRepository::list(&spaces).expect("spaces");
        let missing: usize = spaces
            .iter()
            .map(|space| {
                let missing = database.brain().missing_vectors(space.id, &model, 1000);
                missing.map_or(CHUNKS, |missing| missing.len())
            })
            .sum();
        CHUNKS - missing
    }

    fn active(&self) -> Option<String> {
        let database = Database::open(&self.home.database()).expect("database");
        let active = database.brain().active_model().expect("active");
        active.map(|model| model.name.0)
    }

    fn wait_done(&self, model: &str, count: usize) {
        wait_for(&format!("{count} vectors of {model}"), || {
            (self.done(model) == count).then_some(())
        });
    }

    fn wait_active(&self, model: &str) {
        wait_for(&format!("{model} in use"), || {
            (self.active().as_deref() == Some(model)).then_some(())
        });
    }
}

#[test]
fn fechar_no_meio_da_indexacao_e_reabrir_retoma() {
    let _serial = serial();
    let indexed = Indexed::new();
    indexed.install("antigo");
    let app = indexed.launch();
    indexed.wait_active("antigo");
    app.close();

    indexed.install("novo");
    indexed.allow(1);
    let mut app = indexed.launch();
    indexed.wait_done("novo", 16);
    assert_eq!(indexed.active().as_deref(), Some("antigo"));
    app.ask_to_close();
    indexed.allow(100);
    wait_for("the window to close", || app.exited().then_some(()));
    assert!(
        indexed.done("novo") < CHUNKS,
        "closing does not wait for the whole content"
    );
    assert_eq!(indexed.active().as_deref(), Some("antigo"));

    let kept = indexed.done("novo");
    indexed.allow(0);
    let app = indexed.launch();
    assert_eq!(
        (indexed.done("novo"), indexed.active().as_deref()),
        (kept, Some("antigo"))
    );
    indexed.allow(100);
    indexed.wait_done("novo", CHUNKS);
    indexed.wait_active("novo");
    app.close();
}

#[test]
fn restaurar_espera_a_indexacao_e_cancelar_a_para() {
    let _serial = serial();
    let indexed = Indexed::new();
    let chosen = tempfile::tempdir().expect("chosen");
    indexed.install("novo");
    indexed.allow(1);
    let mut app = indexed.launch();
    indexed.wait_done("novo", 16);

    open_backup(&mut app);
    fill(&mut app, "backup-folder", &chosen.path().display().to_string());
    press(&mut app, "Fazer backup agora");
    app.wait_text("#backup-report", "Backup concluído em");
    press(&mut app, "Ver backups da pasta");
    app.wait("document.querySelector('.list button') !== null");
    app.page.eval("document.querySelector('.list button').click()");
    app.wait("document.getElementById('restore-now') !== null");
    app.page.eval("document.getElementById('restore-now').click()");
    app.wait_text("main", "indexado");
    app.wait_text("main", "espere terminar");
    assert!(
        !indexed.home.logs().contains("backup.restore"),
        "{}",
        indexed.home.logs()
    );

    app.control('5');
    app.wait_text("#search-model", "Indexando o conteúdo sincronizado");
    app.page
        .eval("document.getElementById('search-model').scrollIntoView()");
    app.screenshot("66-indexando");
    app.tab_to("Cancelar indexação");
    app.enter();
    indexed.allow(100);
    app.wait("!document.getElementById('search-model').innerText.includes('Indexando')");
    assert!(indexed.done("novo") < CHUNKS);
    assert_eq!(indexed.active(), None);
    app.close();
}

#[test]
fn a_indexacao_comeca_quando_o_download_termina() {
    let _serial = serial();
    let indexed = Indexed::new();
    let mut app = indexed.launch();
    app.control('5');
    app.wait_text("#model-state", "Indisponível");
    assert_eq!(indexed.done("teste"), 0);

    app.tab_to("Baixar modelo…");
    app.enter();
    app.wait("document.activeElement?.innerText === 'Não baixar'");
    app.tab_to("Baixar agora");
    app.enter();

    indexed.wait_done("teste", CHUNKS);
    indexed.wait_active("teste");
    app.close();
}

#[test]
fn na_troca_de_modelo_a_busca_responde_com_o_anterior_e_depois_com_o_novo() {
    let _serial = serial();
    let indexed = Indexed::new();
    indexed.install("antigo");
    let app = indexed.launch();
    indexed.wait_active("antigo");
    app.close();

    indexed.install("novo");
    let previous = indexed.folder().join("previous");
    std::fs::write(&previous, "antigo").expect("previous");
    indexed.allow(1);
    let mut app = indexed.launch();
    indexed.wait_done("novo", 16);
    app.control('5');
    app.wait_text("#search-model", "Indexando o conteúdo sincronizado");
    app.tab_to("Cancelar indexação");
    app.enter();
    indexed.allow(100);
    app.wait("!document.getElementById('search-model').innerText.includes('Indexando')");
    assert!(indexed.done("novo") < CHUNKS);

    // No word of this question is in the content: what shows up was found by meaning.
    open_search(&mut app);
    ask(&mut app, "inexistente");
    app.wait_text("#search-status", "Busca por palavras e por significado.");
    app.wait("document.querySelectorAll('#search-results li').length === 10");
    assert_eq!(indexed.active().as_deref(), Some("antigo"));
    assert!(previous.exists());
    app.close();

    let mut app = indexed.launch();
    indexed.wait_done("novo", CHUNKS);
    indexed.wait_active("novo");
    wait_for("the previous model to leave", || (!previous.exists()).then_some(()));
    open_search(&mut app);
    ask(&mut app, "inexistente");
    app.wait_text("#search-status", "Busca por palavras e por significado.");
    app.wait("document.querySelectorAll('#search-results li').length === 10");
    app.close();
}
