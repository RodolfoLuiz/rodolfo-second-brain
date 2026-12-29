#![cfg(test)]

mod support;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use adapter_sqlite::{SqliteDatabaseCheck, SqliteSettings};
use adapter_system::SystemClock;
use app::{CardStudies, ReadingClasses, ReadingStudies, SpacesClasses};
use backup::DatabaseCheck;
use brain::{ChunkIndex, EmbedError, Embedder, Model, ModelName, Search};
use cards::{CardContent, DraftRepository, Drafting, DraftingPorts, Origins};
use classes::{ClassEvent, ClassNotes, ClassRepository, ClassRule, EventKey, Lookup, NoteState};
use kernel::{Cfi, ClassId, NoteId, Sha256, SourceRef, SpaceId};
use notes::{NoteEdit, NoteRepository};
use reading::{
    Anchor, Annotation, Book, BookRepository, Color, Mark, Marks, NewMark, Ports, Reading, ReadingError, StudyBook,
    Text,
};
use spaces::{SpaceKind, Spaces};
use support::World;
use sync::{
    BrainIndex, CancelToken, CardGenerator, CardOutput, CardTask, Change, DEFAULT_PROVIDER, Library, LlmConfig,
    Preview, ProviderError, Providers, SyncError, SyncPorts, Synchronizer, embed_pending,
};
use testkit::{FakeInspector, InMemoryBlobs};

struct Generator {
    calls: Arc<AtomicUsize>,
    down: Arc<AtomicBool>,
}

impl CardGenerator for Generator {
    fn generate(&self, task: &CardTask, _: &CancelToken) -> Result<CardOutput, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.down.load(Ordering::SeqCst) {
            return Err(ProviderError::Unavailable);
        }
        Ok(CardOutput::Cards(vec![CardContent::Basic {
            front: format!("O que diz {}?", task.excerpt.hash),
            back: "isto".to_owned(),
        }]))
    }
}

// Deterministic vectors; `installed` can be switched off in the middle of a run.
struct Fake {
    name: &'static str,
    installed: AtomicBool,
    embedded: Mutex<Vec<String>>,
    released: AtomicUsize,
    after_first: Box<dyn Fn() + Send + Sync>,
}

impl Fake {
    fn named(name: &'static str) -> Self {
        Self {
            name,
            installed: AtomicBool::new(true),
            embedded: Mutex::default(),
            released: AtomicUsize::new(0),
            after_first: Box::new(|| {}),
        }
    }

    fn texts(&self) -> Vec<String> {
        self.embedded.lock().expect("embedded").clone()
    }
}

impl Embedder for Fake {
    fn installed(&self) -> Option<Model> {
        self.installed.load(Ordering::SeqCst).then(|| Model {
            name: ModelName(self.name.to_owned()),
            dimensions: 4,
        })
    }

    fn embed(&self, _: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        let first = self.texts().is_empty();
        self.embedded.lock().expect("embedded").extend_from_slice(texts);
        if first {
            (self.after_first)();
        }
        Ok(texts
            .iter()
            .map(|text| {
                let sum: u32 = text.bytes().map(u32::from).sum();
                [1, 3, 7, 11].map(|step| (sum % (251 / step) + 1) as f32).to_vec()
            })
            .collect())
    }

    fn release(&self) {
        self.released.fetch_add(1, Ordering::SeqCst);
    }

    fn retire(&self, _: &Model) {}
}

struct App {
    world: World,
    calls: Arc<AtomicUsize>,
    down: Arc<AtomicBool>,
    providers: Providers,
}

impl App {
    fn new() -> Self {
        let (calls, down) = (Arc::<AtomicUsize>::default(), Arc::<AtomicBool>::default());
        let mut providers = Providers::default();
        let generator = Generator {
            calls: Arc::clone(&calls),
            down: Arc::clone(&down),
        };
        providers.register_cards(DEFAULT_PROVIDER, Arc::new(generator));
        Self {
            world: World::new(),
            calls,
            down,
            providers,
        }
    }

    fn with<T>(&self, work: impl FnOnce(Synchronizer<'_>) -> T) -> T {
        let database = &self.world.database;
        let spaces = database.spaces();
        let studies = CardStudies(Spaces::new(&spaces, self.world.ids.as_ref()));
        let (queue, inbox, origins) = (database.sync_queue(), database.drafts(), database.origins());
        let (notes, books, index) = (database.notes(), database.books(), database.brain());
        let settings = SqliteSettings::new(database.clone());
        let library = Library::new(&notes, &books);
        let brain = BrainIndex {
            index: &index,
            library,
            ids: self.world.ids.as_ref(),
        };
        work(Synchronizer::new(SyncPorts {
            queue: &queue,
            inbox: &inbox,
            studies: &studies,
            origins: &origins,
            library,
            brain: &brain,
            providers: &self.providers,
            config: LlmConfig::new(&settings),
            settings: &settings,
            clock: &SystemClock,
            ids: self.world.ids.as_ref(),
            meaning: None,
        }))
    }

    fn preview(&self, space: SpaceId) -> Preview {
        self.with(|sync| sync.preview(space)).expect("preview")
    }

    fn sync_without(&self, space: SpaceId, excluded: &[SourceRef]) {
        let preview = self.preview(space);
        let run = self.with(|sync| {
            sync.confirm(&preview.provider)?;
            sync.execute(space, &preview, excluded)
        });
        if let Some(run) = run.expect("execute") {
            self.with(|sync| sync.drive(space, run, &CancelToken::default(), &mut |_| {}))
                .expect("drive");
        }
    }

    fn sync(&self, space: SpaceId) {
        self.sync_without(space, &[]);
    }

    fn found(&self, space: SpaceId, question: &str) -> Vec<String> {
        let scope = self.world.spaces(|spaces| spaces.search_scope(space)).expect("scope");
        let index = self.world.database.brain();
        let found = Search::new(&index).run(&scope, question, None).expect("search");
        found.into_iter().map(|one| one.chunk.body).collect()
    }

    fn held(&self, space: SpaceId) -> usize {
        self.world.database.brain().sources(space).expect("sources").len()
    }

    fn active(&self) -> Option<String> {
        let active = self.world.database.brain().active_model().expect("active");
        active.map(|model| model.name.0)
    }

    fn embed(&self, embedder: &Fake, cancel: &CancelToken) {
        let spaces = self.world.spaces(|spaces| spaces.list()).expect("spaces");
        let ids: Vec<SpaceId> = spaces.iter().map(|space| space.id).collect();
        let index = self.world.database.brain();
        embed_pending(&index, embedder, &ids, cancel, &mut |_| {}).expect("embed");
    }

    fn missing(&self, space: SpaceId, model: &str) -> usize {
        let model = ModelName(model.to_owned());
        let index = self.world.database.brain();
        index.missing_vectors(space, &model, 1000).expect("missing").len()
    }

    fn edit(&self, note: NoteId, body: &str) {
        let revision = self.world.read(note).revision;
        let edit = NoteEdit {
            body: Some(body),
            ..NoteEdit::default()
        };
        self.world
            .notes(|notes| notes.save(note, revision, edit))
            .expect("save");
    }

    fn highlight(&self, space: SpaceId, quote: &str) -> Sha256 {
        let books = self.world.database.books();
        let book = Sha256::from_bytes([3; 32]);
        let now = time::OffsetDateTime::UNIX_EPOCH;
        books
            .add(
                &Book {
                    sha256: book,
                    size: 10,
                    title: Some(Text::new("Livro Sintético")),
                    authors: Vec::new(),
                    language: None,
                    cover: None,
                },
                &StudyBook {
                    space,
                    book,
                    fallback_title: Text::new("livro"),
                    position: None,
                    added_at: now,
                },
            )
            .expect("book");
        let annotation = Annotation {
            id: kernel::AnnotationId::from(self.world.ids.next_id()),
            space,
            book,
            mark: Mark::Highlight(Color::Yellow),
            anchor: Anchor::new(
                "epubcfi(/6/4!/4/2,/1:0,/1:9)".parse::<Cfi>().expect("cfi"),
                quote,
                "antes",
                "depois",
                "Capítulo 1",
            ),
            note: None,
            class: None,
            created_at: now,
            updated_at: now,
            revision: 1,
        };
        books.insert_annotation(&annotation).expect("annotation");
        book
    }
}

#[test]
fn editar_sem_sincronizar() {
    let app = App::new();
    let ml = app.world.study("ML");
    let note = app.world.note(ml, "Gradiente", "O gradiente desce.");
    app.sync(ml);

    app.edit(note, "O momentum acelera.");

    assert_eq!(app.world.read(note).body.as_str(), "O momentum acelera.");
    assert_eq!(app.found(ml, "momentum"), Vec::<String>::new());
    assert_eq!(app.found(ml, "gradiente"), ["O gradiente desce."]);
    assert_eq!(app.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn o_sync_leva_notas_e_marcacoes_ao_brain_em_trechos_com_titulo_e_caminho() {
    let app = App::new();
    let ml = app.world.study("ML");
    let long: Vec<String> = (0..16)
        .map(|n| format!("p{n}: {}", "otimização estocástica. ".repeat(18)))
        .collect();
    let body = format!("# Redes\n\n## Treino\n\n{}", long.join("\n\n"));
    app.world.note(ml, "Aula", &body);
    app.highlight(ml, "a regularização reduz a variância");

    app.sync(ml);

    let scope = app.world.spaces(|spaces| spaces.search_scope(ml)).expect("scope");
    let index = app.world.database.brain();
    let notes = Search::new(&index).run(&scope, "estocástica", None).expect("search");
    assert!(notes.len() >= 4, "split by size: {}", notes.len());
    assert!(notes.iter().all(|one| one.chunk.title == "Aula"
        && one.chunk.headings == ["Redes", "Treino"]
        && one.chunk.body.chars().count() <= sync::EXCERPT_LIMIT_CHARS));
    let marks = app.found(ml, "regularização");
    assert_eq!(marks, ["Trecho marcado:\na regularização reduz a variância"]);
}

#[test]
fn excluir_um_item() {
    let app = App::new();
    let ml = app.world.study("ML");
    let left = app.world.note(ml, "Fora", "A entropia cruzada.");
    app.world.note(ml, "Dentro", "O gradiente desce.");

    app.sync_without(ml, &[SourceRef::note(left)]);

    assert_eq!(app.found(ml, "entropia"), Vec::<String>::new());
    assert_eq!(app.found(ml, "gradiente").len(), 1);
    assert_eq!(app.calls.load(Ordering::SeqCst), 1);
    let pending: Vec<SourceRef> = app
        .preview(ml)
        .items
        .into_iter()
        .filter(|item| item.change == Change::New)
        .map(|item| item.source)
        .collect();
    assert_eq!(pending, [SourceRef::note(left)]);
}

#[test]
fn sync_repetido() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Gradiente", "O gradiente desce.");
    app.sync(ml);
    let embedder = Fake::named("a");
    app.embed(&embedder, &CancelToken::default());
    let drafts = app.world.database.drafts().drafts(ml).expect("drafts");

    app.sync(ml);

    assert_eq!(app.calls.load(Ordering::SeqCst), 1);
    assert_eq!(app.world.database.drafts().drafts(ml).expect("drafts"), drafts);
    assert_eq!(app.found(ml, "gradiente"), ["O gradiente desce."]);
    assert_eq!(app.missing(ml, "a"), 0, "the vectors are kept");
}

#[test]
fn provedor_indisponivel() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Gradiente", "O gradiente desce.");
    app.down.store(true, Ordering::SeqCst);

    app.sync(ml);

    assert_eq!(app.found(ml, "gradiente"), ["O gradiente desce."]);
    let runs = sync::SyncRepository::runs(&app.world.database.sync_queue(), ml).expect("runs");
    let progress = app.with(|sync| sync.progress(ml, runs[0])).expect("progress");
    assert_eq!((progress.pending, progress.done), (1, 0));
}

#[test]
fn nota_excluida() {
    let app = App::new();
    let ml = app.world.study("ML");
    let note = app.world.note(ml, "Gradiente", "O gradiente desce.");
    app.sync(ml);
    let database = &app.world.database;
    let spaces = database.spaces();
    let studies = CardStudies(Spaces::new(&spaces, app.world.ids.as_ref()));
    let inbox = database.drafts();
    let drafting = Drafting::new(DraftingPorts {
        drafts: &inbox,
        studies: &studies,
        clock: &SystemClock,
        ids: app.world.ids.as_ref(),
        meaning: None,
    });
    let draft = inbox.drafts(ml).expect("drafts").remove(0);
    drafting.approve(ml, draft.id(), draft.revision()).expect("approve");

    app.world.notes(|notes| notes.trash(note)).expect("trash");
    assert_eq!(app.held(ml), 1, "the trash waits for the Sync");
    app.sync(ml);

    assert_eq!(app.found(ml, "gradiente"), Vec::<String>::new());
    let cards = cards::CardRepository::cards(&database.cards(), ml).expect("cards");
    assert_eq!(cards.len(), 1);
    assert!(!database.origins().holds(ml, &SourceRef::note(note)).expect("origin"));
}

#[test]
fn a_nota_recuperada_da_lixeira_volta_no_sync_seguinte() {
    let app = App::new();
    let ml = app.world.study("ML");
    let note = app.world.note(ml, "Gradiente", "O gradiente desce.");
    app.sync(ml);
    app.world.notes(|notes| notes.trash(note)).expect("trash");
    app.sync(ml);
    assert_eq!(app.held(ml), 0);

    app.world.notes(|notes| notes.restore(note)).expect("restore");
    app.sync(ml);

    assert_eq!(app.found(ml, "gradiente"), ["O gradiente desce."]);
    assert_eq!(app.calls.load(Ordering::SeqCst), 1, "nothing is generated again");
}

#[test]
fn a_exclusao_definitiva_tira_o_conteudo_do_brain_na_mesma_hora() {
    let app = App::new();
    let ml = app.world.study("ML");
    let note = app.world.note(ml, "Gradiente", "O gradiente desce.");
    let kept = app.world.note(ml, "Outra", "A entropia cruzada.");
    app.sync(ml);
    app.embed(&Fake::named("a"), &CancelToken::default());
    app.world.notes(|notes| notes.trash(note)).expect("trash");

    let far = time::OffsetDateTime::now_utc() + time::Duration::days(1);
    let repository = app.world.database.notes();
    assert!(repository.purge(note, far).expect("purge"));

    assert_eq!(app.found(ml, "gradiente"), Vec::<String>::new());
    assert_eq!(
        app.world.database.brain().sources(ml).expect("sources"),
        [SourceRef::note(kept)]
    );
    assert!(!repository.purge(kept, far).expect("not in the trash"));
    assert_eq!(app.found(ml, "entropia").len(), 1);
}

#[test]
fn o_que_nunca_terminou_de_gerar_cards_tambem_sai_do_brain() {
    let app = App::new();
    let ml = app.world.study("ML");
    let trashed = app.world.note(ml, "Gradiente", "O gradiente desce.");
    let emptied = app.world.note(ml, "Outra", "A entropia cruzada.");
    app.down.store(true, Ordering::SeqCst);
    app.sync(ml);
    assert_eq!(app.held(ml), 2);

    app.world.notes(|notes| notes.trash(trashed)).expect("trash");
    app.edit(emptied, "");
    app.sync(ml);

    assert_eq!(app.held(ml), 0);
}

#[test]
fn livro_removido_do_estudo_sai_do_brain_no_sync() {
    let app = App::new();
    let ml = app.world.study("ML");
    let book = app.highlight(ml, "a regularização reduz a variância");
    app.sync(ml);
    assert_eq!(app.held(ml), 1);

    let marks = Marks { total: 1, notes: 0 };
    app.world.database.books().remove_book(ml, book, marks).expect("remove");
    app.sync(ml);

    assert_eq!(app.held(ml), 0);
    assert_eq!(app.found(ml, "regularização"), Vec::<String>::new());
}

#[test]
fn a_carga_inicial_leva_o_que_ja_foi_sincronizado_e_so_isso() {
    let app = App::new();
    let ml = app.world.study("ML");
    let synced = app.world.note(ml, "Antiga", "O gradiente desce.");
    let changed = app.world.note(ml, "Mudou", "A entropia cruzada.");
    app.sync(ml);
    // As if the Sync above had run before there was a brain.
    let index = app.world.database.brain();
    for note in [synced, changed] {
        index.remove(ml, &SourceRef::note(note)).expect("remove");
    }
    app.edit(changed, "A divergência de Kullback.");
    app.world.note(ml, "Nunca", "O momentum acelera.");

    app.with(|sync| sync.catch_up(ml)).expect("catch up");

    assert_eq!(index.sources(ml).expect("sources"), [SourceRef::note(synced)]);
    assert_eq!(app.calls.load(Ordering::SeqCst), 2);
}

#[test]
fn notas_de_projeto_nao_entram_sozinhas() {
    let app = App::new();
    let ml = app.world.study("ML");
    let project = app
        .world
        .spaces(|spaces| spaces.create(SpaceKind::Project, "brain"))
        .expect("project")
        .id;
    app.world.link(project, ml);
    app.world.note(project, "Arquitetura", "O adaptador hexagonal.");
    app.world.note(ml, "Gradiente", "O gradiente desce.");

    app.sync(ml);
    app.with(|sync| sync.catch_up(ml)).expect("catch up");
    let refused = app.with(|sync| sync.catch_up(project));
    app.embed(&Fake::named("a"), &CancelToken::default());

    assert!(matches!(refused, Err(SyncError::Cards(_))), "{refused:?}");
    assert_eq!(app.held(project), 0);
    assert_eq!(app.found(ml, "hexagonal"), Vec::<String>::new());
}

#[test]
fn sem_modelo_o_sync_grava_o_texto_e_nenhum_vetor_e_calculado() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Gradiente", "O gradiente desce.");
    app.sync(ml);
    let embedder = Fake::named("a");
    embedder.installed.store(false, Ordering::SeqCst);

    app.embed(&embedder, &CancelToken::default());

    assert_eq!(app.found(ml, "gradiente"), ["O gradiente desce."]);
    assert_eq!((embedder.texts().len(), app.active()), (0, None));
}

#[test]
fn os_vetores_sao_calculados_uma_vez_o_modelo_ativado_e_a_memoria_liberada() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Gradiente", "# Otimização\n\nO gradiente desce.");
    app.sync(ml);
    let embedder = Fake::named("a");

    app.embed(&embedder, &CancelToken::default());

    assert_eq!(embedder.texts(), ["Gradiente\nOtimização\nO gradiente desce."]);
    assert_eq!(app.active().as_deref(), Some("a"));
    assert_eq!(embedder.released.load(Ordering::SeqCst), 1);
    app.embed(&embedder, &CancelToken::default());
    assert_eq!(embedder.texts().len(), 1);
}

fn many_notes(app: &App, space: SpaceId) {
    for n in 0..sync::EMBED_BATCH + 4 {
        app.world
            .note(space, &format!("Nota {n}"), &format!("conteúdo número {n}."));
    }
}

#[test]
fn reindexacao_interrompida() {
    let app = App::new();
    let ml = app.world.study("ML");
    many_notes(&app, ml);
    app.sync(ml);
    app.embed(&Fake::named("a"), &CancelToken::default());
    let cancel = CancelToken::default();
    let mut second = Fake::named("b");
    let closing = cancel.clone();
    second.after_first = Box::new(move || closing.cancel());

    app.embed(&second, &cancel);

    assert_eq!(app.active().as_deref(), Some("a"));
    assert_eq!(app.missing(ml, "b"), 4);
    assert_eq!(second.released.load(Ordering::SeqCst), 1);
    let scope = app.world.spaces(|spaces| spaces.search_scope(ml)).expect("scope");
    let index = app.world.database.brain();
    let old = index.search_vectors(&scope, &ModelName("a".to_owned()), &[1.0; 4], 100);
    assert_eq!(old.expect("old model")[0].hits.len(), sync::EMBED_BATCH + 4);
    let database = app.world.layout.data.database();
    SqliteDatabaseCheck
        .inspect(&database)
        .expect("a partial index is still a sound backup");

    let resumed = Fake::named("b");
    app.embed(&resumed, &CancelToken::default());

    assert_eq!(resumed.texts().len(), 4, "only what was left");
    assert_eq!(app.active().as_deref(), Some("b"));
}

#[test]
fn remover_o_modelo_no_meio_deixa_o_indice_coerente() {
    let app = App::new();
    let ml = app.world.study("ML");
    many_notes(&app, ml);
    app.sync(ml);
    let mut embedder = Fake::named("a");
    let installed = Arc::new(AtomicBool::new(true));
    let removed = Arc::clone(&installed);
    embedder.after_first = Box::new(move || removed.store(false, Ordering::SeqCst));
    let embedder = Removable {
        inner: embedder,
        installed,
    };

    let spaces = [ml];
    let index = app.world.database.brain();
    embed_pending(&index, &embedder, &spaces, &CancelToken::default(), &mut |_| {}).expect("stops quietly");

    assert_eq!(app.active(), None);
    assert_eq!(app.missing(ml, "a"), 4);
    assert_eq!(embedder.inner.released.load(Ordering::SeqCst), 1);
    assert_eq!(app.found(ml, "conteúdo").len(), brain::RESULTS);
}

struct Removable {
    inner: Fake,
    installed: Arc<AtomicBool>,
}

impl Embedder for Removable {
    fn installed(&self) -> Option<Model> {
        self.inner.installed().filter(|_| self.installed.load(Ordering::SeqCst))
    }

    fn embed(&self, model: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.inner.embed(model, texts)
    }

    fn release(&self) {
        self.inner.release();
    }

    fn retire(&self, kept: &Model) {
        self.inner.retire(kept);
    }
}

#[test]
fn o_vetor_de_um_trecho_que_mudou_durante_o_calculo_nao_e_gravado() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Gradiente", "O gradiente desce.");
    app.sync(ml);
    let mut embedder = Fake::named("a");
    let database = app.world.database.clone();
    embedder.after_first = Box::new(move || {
        let index = database.brain();
        let mut chunk = index
            .missing_vectors(ml, &ModelName("a".to_owned()), 1)
            .expect("missing")
            .remove(0);
        chunk.title = "Descida".to_owned();
        let source = chunk.source.clone();
        index.replace(ml, &source, &[chunk]).expect("renamed meanwhile");
    });

    app.embed(&embedder, &CancelToken::default());

    assert_eq!(
        embedder.texts(),
        ["Gradiente\nO gradiente desce.", "Descida\nO gradiente desce."],
        "the vector of the old text is thrown away and the new one computed"
    );
    assert_eq!(app.missing(ml, "a"), 0);
}

struct NoNotes;

impl ClassNotes for NoNotes {
    fn create(&self, _: NoteId, _: SpaceId, _: &str) -> Result<(), Lookup> {
        Err(Lookup::Notes)
    }

    fn state(&self, _: NoteId) -> Result<NoteState, Lookup> {
        Ok(NoteState::Gone)
    }
}

impl App {
    fn read<T>(&self, work: impl FnOnce(Reading<'_>) -> T) -> T {
        let database = &self.world.database;
        let studies = Arc::new(database.spaces());
        let classes = ReadingClasses {
            repository: Arc::new(database.classes()),
            studies: Arc::new(SpacesClasses(studies.clone())),
            notes: Arc::new(NoNotes),
            clock: Arc::new(SystemClock),
            ids: self.world.ids.clone(),
        };
        work(Reading::new(Ports {
            repository: &database.books(),
            studies: &ReadingStudies(studies),
            classes: &classes,
            inspector: &FakeInspector::default(),
            blobs: &InMemoryBlobs::default(),
            clock: &SystemClock,
            ids: self.world.ids.as_ref(),
        }))
    }

    fn class(&self, study: SpaceId, title: &str) -> ClassId {
        let classes = self.world.database.classes();
        let mut rules = classes.rules().expect("rules");
        let rule = ClassRule {
            study,
            prefix: title.to_owned(),
        };
        rules.push(rule);
        classes.replace_rules(&rules).expect("rules");
        let class = ClassEvent {
            id: ClassId::from(self.world.ids.next_id()),
            key: EventKey {
                calendar: "aulas".to_owned(),
                event: title.to_owned(),
            },
            title: title.to_owned(),
            start: time::OffsetDateTime::UNIX_EPOCH,
            end: time::OffsetDateTime::UNIX_EPOCH + time::Duration::HOUR,
            all_day: false,
            removed: false,
            chosen: None,
            note: None,
            reserved: None,
            marked: None,
        };
        classes.apply(std::slice::from_ref(&class), &[], None).expect("class");
        class.id
    }
}

#[test]
fn vinculo_nao_cruza_estudos() {
    let app = App::new();
    let (ml, rl) = (app.world.study("ML"), app.world.study("RL"));
    app.highlight(rl, "a política escolhe a ação");
    let book = app.highlight(ml, "o gradiente aponta a subida");
    let (ours, theirs) = (app.class(ml, "ML T1"), app.class(rl, "RL P1"));
    let anchor = Anchor::new(
        "epubcfi(/6/4!/4/4,/1:0,/1:9)".parse::<Cfi>().expect("cfi"),
        "a convexidade garante um mínimo",
        "",
        "",
        "Capítulo 1",
    );
    let new = NewMark {
        mark: Mark::Underline,
        anchor: &anchor,
        note: None,
        class: Some(ours),
    };
    let made = app.read(|reading| reading.mark(ml, book, new)).expect("mark");
    app.sync(ml);
    app.sync(rl);

    let foreign = app.read(|reading| reading.annotations(rl, book)).expect("book");
    assert_eq!(foreign.len(), 1);
    assert!(foreign.iter().all(|one| one.id != made.id && one.class.is_none()));
    for class in [ours, theirs] {
        assert_eq!(app.read(|reading| reading.class_marks(rl, class)), Ok(vec![]));
    }
    assert_eq!(app.found(rl, "convexidade"), Vec::<String>::new());
    assert_eq!(app.found(ml, "convexidade").len(), 1);
    assert_eq!(
        app.read(|reading| reading.mark(rl, book, new)),
        Err(ReadingError::ClassNotFound)
    );
    assert_eq!(
        app.read(|reading| reading.assign(ml, made.id, Some(theirs))),
        Err(ReadingError::ClassNotFound)
    );
}

#[test]
fn sync_depois_de_vincular() {
    let app = App::new();
    let ml = app.world.study("ML");
    let book = app.highlight(ml, "o gradiente aponta a subida");
    let class = app.class(ml, "ML T1");
    app.sync(ml);
    let drafts = app.world.database.drafts().drafts(ml).expect("drafts");
    assert_eq!((app.calls.load(Ordering::SeqCst), drafts.len()), (1, 1));
    let before = app
        .read(|reading| reading.annotations(ml, book))
        .expect("marks")
        .remove(0);

    let linked = app
        .read(|reading| reading.assign(ml, before.id, Some(class)))
        .expect("assign");
    assert_eq!(
        linked,
        Annotation {
            class: Some(class),
            ..before
        }
    );
    let preview = app.preview(ml);
    assert!(
        preview.items.iter().all(|item| item.change == Change::Unchanged),
        "{preview:?}"
    );
    app.sync(ml);

    assert_eq!(app.calls.load(Ordering::SeqCst), 1);
    assert_eq!(app.world.database.drafts().drafts(ml).expect("drafts"), drafts);
}
