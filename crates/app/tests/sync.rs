#![cfg(test)]

mod support;

use std::ffi::OsString;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_llm::{ClaudeCode, ClaudeCodeConfig};
use adapter_sqlite::SqliteSettings;
use adapter_system::SystemClock;
use app::CardStudies;
use cards::{
    CardContent, CardDraft, CardRepository, Cards, DraftInbox, DraftRepository, Drafting, DraftingPorts, Generation,
    Ports, Proposal, ProposalPorts, Proposals, Rating,
};
use kernel::{Cfi, NoteId, Sha256, SourceRef, SpaceId, SyncRunId};
use notes::NoteEdit;
use reading::{Anchor, Annotation, Book, BookRepository, Color, Mark, StudyBook, Text};
use serde_json::json;
use spaces::Spaces;
use support::{SERVER, World, basic};
use sync::{
    CancelToken, CardGenerator, CardOutput, CardTask, Change, DEFAULT_PROVIDER, Failure, JobState, Library, LlmConfig,
    NoBrain, Preview, ProviderError, ProviderId, Providers, SyncError, SyncKind, SyncPorts, SyncRepository,
    Synchronizer, TaskConfig, TaskKind,
};
use testkit::{FakeScheduler, build_fake_claude};
use time::OffsetDateTime;

type Answer = dyn Fn(&CardTask) -> Result<CardOutput, ProviderError> + Send + Sync;

struct Recorder {
    sent: Arc<Mutex<Vec<String>>>,
    answer: Box<Answer>,
}

impl CardGenerator for Recorder {
    fn generate(&self, task: &CardTask, _: &CancelToken) -> Result<CardOutput, ProviderError> {
        let mut sent = self.sent.lock().expect("sent");
        sent.push(task.excerpt.text.as_data().to_owned());
        (self.answer)(task)
    }
}

fn card(front: &str, back: &str) -> CardContent {
    CardContent::Basic {
        front: front.to_owned(),
        back: back.to_owned(),
    }
}

fn one_card_per_excerpt(task: &CardTask) -> Result<CardOutput, ProviderError> {
    let front = format!("O que diz {}?", task.excerpt.hash);
    Ok(CardOutput::Cards(vec![card(&front, "isto")]))
}

struct App {
    world: World,
    sent: Arc<Mutex<Vec<String>>>,
    providers: Providers,
}

impl App {
    fn new() -> Self {
        Self::answering(one_card_per_excerpt)
    }

    fn answering(answer: impl Fn(&CardTask) -> Result<CardOutput, ProviderError> + Send + Sync + 'static) -> Self {
        let sent: Arc<Mutex<Vec<String>>> = Arc::default();
        let recorder = Recorder {
            sent: Arc::clone(&sent),
            answer: Box::new(answer),
        };
        let mut providers = Providers::default();
        providers.register_cards(DEFAULT_PROVIDER, Arc::new(recorder));
        Self {
            world: World::new(),
            sent,
            providers,
        }
    }

    fn with<T>(&self, work: impl FnOnce(Synchronizer<'_>) -> T) -> T {
        let database = &self.world.database;
        let spaces = database.spaces();
        let studies = CardStudies(Spaces::new(&spaces, self.world.ids.as_ref()));
        let (queue, inbox, origins) = (database.sync_queue(), database.drafts(), database.origins());
        let (notes, books) = (database.notes(), database.books());
        let settings = SqliteSettings::new(database.clone());
        work(Synchronizer::new(SyncPorts {
            queue: &queue,
            inbox: &inbox,
            studies: &studies,
            origins: &origins,
            library: Library::new(&notes, &books),
            brain: &NoBrain,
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

    fn run(&self, space: SpaceId) -> Option<SyncRunId> {
        let preview = self.preview(space);
        let run = self.with(|sync| {
            sync.confirm(&preview.provider)?;
            sync.execute(space, &preview, &[])
        });
        let run = run.expect("execute")?;
        self.drive(space, run);
        Some(run)
    }

    fn drive(&self, space: SpaceId, run: SyncRunId) {
        self.with(|sync| sync.drive(space, run, &CancelToken::default(), &mut |_| {}))
            .expect("drive");
    }

    fn drafts(&self, space: SpaceId) -> Vec<CardDraft> {
        self.world.database.drafts().drafts(space).expect("drafts")
    }

    fn sent(&self) -> Vec<String> {
        self.sent.lock().expect("sent").clone()
    }

    fn states(&self, space: SpaceId, run: SyncRunId) -> Vec<(JobState, Option<Failure>)> {
        let run = self.world.database.sync_queue().run(space, run).expect("run");
        run.tasks.iter().map(|task| (task.state, task.failure)).collect()
    }

    fn save(&self, note: NoteId, body: &str) {
        let revision = self.world.read(note).revision;
        let edit = NoteEdit {
            body: Some(body),
            ..NoteEdit::default()
        };
        self.world
            .notes(|notes| notes.save(note, revision, edit))
            .expect("save");
    }

    fn highlight(&self, space: SpaceId, quote: &str, note: Option<&str>) -> SourceRef {
        let books = self.world.database.books();
        let book = Sha256::from_bytes([3; 32]);
        let now = OffsetDateTime::UNIX_EPOCH;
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
        let cfi = "epubcfi(/6/4!/4/2,/1:0,/1:9)".parse::<Cfi>().expect("cfi");
        let annotation = Annotation {
            id: kernel::AnnotationId::from(self.world.ids.next_id()),
            space,
            book,
            mark: Mark::Highlight(Color::Yellow),
            anchor: Anchor::new(
                cfi,
                quote,
                "TEXTO-DO-LIVRO-ANTES",
                "TEXTO-DO-LIVRO-DEPOIS",
                "Capítulo 1",
            ),
            note: note.map(Text::new),
            class: None,
            created_at: now,
            updated_at: now,
            revision: 1,
        };
        books.insert_annotation(&annotation).expect("annotation");
        annotation.source()
    }
}

fn paragraph(tag: &str) -> String {
    format!("{tag}: {}", "explicação detalhada do assunto. ".repeat(15))
}

fn long_note(paragraphs: &[String]) -> String {
    paragraphs.join("\n\n")
}

#[test]
fn alterar_um_paragrafo() {
    let app = App::new();
    let ml = app.world.study("ML");
    let mut paragraphs: Vec<String> = (0..16).map(|n| paragraph(&format!("p{n}"))).collect();
    let note = app.world.note(ml, "Longa", &long_note(&paragraphs));
    app.run(ml).expect("first");
    let first = app.sent().len();
    assert!(first >= 3, "{first}");

    paragraphs[7] = paragraph("sete, reescrito");
    app.save(note, &long_note(&paragraphs));
    let run = app.run(ml).expect("second");

    let again = app.sent().split_off(first);
    assert_eq!(again.len(), 1);
    assert!(again[0].contains("sete, reescrito"));
    assert_eq!(app.states(ml, run), [(JobState::Done, None)]);
}

#[test]
fn nota_alterada_com_cards_em_revisao() {
    let app = App::new();
    let ml = app.world.study("ML");
    let note = app.world.note(ml, "Gradiente", "O gradiente aponta para a subida.");
    app.run(ml).expect("first");
    let draft = app.drafts(ml).remove(0);
    let database = &app.world.database;
    let spaces = database.spaces();
    let studies = CardStudies(Spaces::new(&spaces, app.world.ids.as_ref()));
    let (inbox, repository) = (database.drafts(), database.cards());
    let drafting = Drafting::new(DraftingPorts {
        drafts: &inbox,
        studies: &studies,
        clock: &SystemClock,
        ids: app.world.ids.as_ref(),
        meaning: None,
    });
    let approved = drafting.approve(ml, draft.id(), draft.revision()).expect("approve");
    let reviews = Cards::new(Ports {
        repository: &repository,
        studies: &studies,
        scheduler: &FakeScheduler,
        clock: &SystemClock,
        ids: app.world.ids.as_ref(),
    });
    let unit = approved.units().next().expect("unit");
    let shown = reviews.present(ml, unit).expect("present");
    reviews
        .answer(&shown, Rating::Good, Duration::from_secs(3))
        .expect("answer");
    let card_before = reviews.list(ml).expect("cards");
    let history_before = repository.unit_history(ml, unit).expect("history");
    let schedule_before = repository.state(ml, unit).expect("state");
    assert_eq!(history_before.len(), 1);

    app.save(note, "O gradiente aponta para a descida quando negado.");
    app.run(ml).expect("second");

    assert_eq!(reviews.list(ml).expect("cards"), card_before);
    assert_eq!(repository.unit_history(ml, unit).expect("history"), history_before);
    assert_eq!(repository.state(ml, unit).expect("state"), schedule_before);
    let pending: Vec<CardDraft> = app
        .drafts(ml)
        .into_iter()
        .filter(|draft| draft.state().is_pending())
        .collect();
    assert_eq!(pending.len(), 1);
    assert_ne!(pending[0].content(), &approved.content);
}

fn poison(app: &App, space: SpaceId) -> Vec<String> {
    let raw = rusqlite::Connection::open(app.world.layout.data.database()).expect("raw");
    for table in ["note", "annotation"] {
        let sql = format!("UPDATE {table} SET created_at = 9223372036854775807 WHERE space_id = ?1");
        assert_eq!(raw.execute(&sql, [space.to_string()]).expect("poison"), 1, "{table}");
    }
    rows(&raw, space)
}

fn rows(raw: &rusqlite::Connection, space: SpaceId) -> Vec<String> {
    let sql = "SELECT quote(title) || quote(body) || quote(revision) || quote(updated_at) FROM note WHERE space_id = ?1 \
               UNION ALL SELECT quote(quote) || quote(revision) || quote(updated_at) FROM annotation \
               WHERE space_id = ?1";
    let mut statement = raw.prepare(sql).expect("rows");
    let rows = statement
        .query_map([space.to_string()], |row| row.get(0))
        .expect("rows");
    rows.collect::<rusqlite::Result<_>>().expect("rows")
}

#[test]
fn estudo_ligado() {
    let app = App::new();
    let ml = app.world.study("ML");
    let statistics = app.world.study("Estatística");
    app.world.link(ml, statistics);
    app.world.note(ml, "Nossa", "conteúdo de ML");
    app.world.note(statistics, "Alheia", "SEGREDO-da-estatística");
    app.highlight(statistics, "SEGREDO-do-livro-alheio", None);
    let before = poison(&app, statistics);
    assert!(
        app.with(|sync| sync.preview(statistics)).is_err(),
        "the poison must be noticed"
    );

    let preview = app.preview(ml);
    app.run(ml).expect("run");

    assert_eq!(preview.items.len(), 1);
    assert_eq!(app.sent().len(), 1);
    assert!(app.sent().iter().all(|text| !text.contains("SEGREDO")));
    let raw = rusqlite::Connection::open(app.world.layout.data.database()).expect("raw");
    assert_eq!(rows(&raw, statistics), before);
    assert_eq!(app.drafts(statistics), []);
    assert_eq!(app.world.database.sync_queue().runs(statistics).expect("runs"), []);
}

#[test]
fn gerar_cards_em_estudo_ligado() {
    let app = App::new();
    let ml = app.world.study("ML");
    let statistics = app.world.study("Estatística");
    app.world.link(ml, statistics);
    let ours = app.world.note(ml, "Nossa", "conteúdo de ML");
    app.world.note(statistics, "Alheia", "SEGREDO-da-estatística");

    app.run(ml).expect("run");

    assert!(
        app.sent()
            .iter()
            .all(|text| text.contains("conteúdo de ML") && !text.contains("SEGREDO"))
    );
    let drafts = app.drafts(ml);
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].source(), &SourceRef::note(ours));
    assert_eq!(app.drafts(statistics), []);
}

#[test]
fn resposta_invalida() {
    let mut app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Nota", "texto");
    let record = tempfile::tempdir().expect("record");
    let proposal = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": "propose_cards",
        "arguments": {"cards": [{"type": "basic", "front": "Por que subir?", "back": "porque sim"}]},
    }});
    for (name, value) in [
        ("plan", "mcp".to_owned()),
        ("requests", proposal.to_string()),
        ("stdout", "isto não é o formato esperado".to_owned()),
    ] {
        std::fs::write(record.path().join(name), value).expect("instructions");
    }
    let mut environment: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    environment.push(("FAKE_CLAUDE_DIR".into(), record.path().into()));
    let claude = ClaudeCode::new(ClaudeCodeConfig {
        executable: Some(build_fake_claude(&record.path().join("cli"))),
        mcp_server: SERVER.into(),
        mcp_arguments: app.world.arguments(&[]),
        scratch: record.path().join("scratch"),
        environment,
    });
    app.providers.register_cards(DEFAULT_PROVIDER, Arc::new(claude));

    let run = app.run(ml).expect("run");

    let responses = std::fs::read_to_string(record.path().join("responses")).expect("responses");
    assert!(
        responses.contains("accepted"),
        "the proposal reached the tools: {responses}"
    );
    assert_eq!(
        app.states(ml, run),
        [(JobState::Pending, Some(Failure::InvalidResponse))]
    );
    let shelf = app.world.database.drafts().shelf(ml).expect("shelf");
    assert_eq!((shelf.drafts.len(), shelf.cards.len()), (0, 0));
    let progress = app.with(|sync| sync.progress(ml, run)).expect("progress");
    assert_eq!((progress.done, progress.pending, progress.waiting_approval), (0, 1, 0));
    assert_eq!(progress.failures.len(), 1);
    assert_eq!(progress.failures[0].1, Failure::InvalidResponse);
}

#[test]
fn mesma_proposta_por_caminhos_diferentes() {
    let long = "a".repeat(301);
    let invalid = long.clone();
    let app = App::answering(move |_| Ok(CardOutput::Cards(vec![card(&invalid, "resposta")])));
    let ml = app.world.study("ML");
    let note = app.world.note(ml, "Nota", "texto");
    let client = app.world.connect(&["--space", "ML"]);

    let by_tool = client.ok(
        "propose_cards",
        json!({"cards": [basic(&long, "resposta", &SourceRef::note(note).to_string())]}),
    );
    let preview = app.preview(ml);
    let run = app
        .with(|sync| {
            sync.confirm(&preview.provider)?;
            sync.execute(ml, &preview, &[])
        })
        .expect("execute")
        .expect("run");
    let mut by_sync = Vec::new();
    app.with(|sync| {
        sync.drive(ml, run, &CancelToken::default(), &mut |step| {
            if let sync::Step::Completed(submission) = step {
                by_sync.extend(submission.rejected.iter().map(|one| one.rejection));
            }
        })
    })
    .expect("drive");

    assert_eq!(by_sync.len(), 1);
    assert_eq!(by_tool["rejected"][0]["reason"], by_sync[0].reason.to_string());
    assert_eq!(
        by_tool["rejected"][0]["limit"],
        by_sync[0].reason.limit().expect("limit")
    );
    assert_eq!(by_tool["rejected"][0]["field"], "front");
    assert_eq!(app.drafts(ml), []);
    let spaces = app.world.database.spaces();
    let studies = CardStudies(Spaces::new(&spaces, app.world.ids.as_ref()));
    let (inbox, origins) = (app.world.database.drafts(), app.world.database.origins());
    let proposals = Proposals::new(ProposalPorts {
        inbox: &inbox,
        studies: &studies,
        origins: &origins,
        clock: &SystemClock,
        ids: app.world.ids.as_ref(),
        meaning: None,
    });
    let proposal = Proposal {
        content: card(&long, "resposta"),
        source: Some(SourceRef::note(note)),
    };
    let direct = proposals.submit(ml, Generation::Tool, vec![proposal]).expect("submit");
    assert_eq!(direct.rejected[0].rejection, by_sync[0]);
}

#[test]
fn a_repeated_sync_neither_calls_the_provider_nor_creates_drafts() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Nota", "texto");
    app.highlight(ml, "trecho marcado", Some("minha nota"));
    app.run(ml).expect("first");
    let (sent, drafts) = (app.sent().len(), app.drafts(ml));

    assert_eq!(app.run(ml), None);

    assert_eq!(app.sent().len(), sent);
    assert_eq!(app.drafts(ml), drafts);
    assert!(
        app.preview(ml)
            .items
            .iter()
            .all(|item| item.change == Change::Unchanged)
    );
}

#[test]
fn the_preview_tells_new_changed_removed_and_unchanged_apart() {
    let app = App::new();
    let ml = app.world.study("ML");
    let kept = app.world.note(ml, "Fica", "igual");
    let edited = app.world.note(ml, "Muda", "antes");
    let trashed = app.world.note(ml, "Sai", "vai embora");
    app.run(ml).expect("first");
    app.save(edited, "depois");
    app.world.notes(|notes| notes.trash(trashed)).expect("trash");
    let added = app.world.note(ml, "Nova", "chegou");
    let highlight = app.highlight(ml, "grifo", None);

    let preview = app.preview(ml);

    let of = |source: &SourceRef| {
        let item = preview.items.iter().find(|item| &item.source == source);
        item.map(|item| (item.change, item.kind, item.excerpts.len()))
    };
    let note = |id| SourceRef::note(id);
    assert_eq!(of(&note(kept)), Some((Change::Unchanged, Some(SyncKind::Note), 0)));
    assert_eq!(of(&note(edited)), Some((Change::Changed, Some(SyncKind::Note), 1)));
    assert_eq!(of(&note(trashed)), Some((Change::Removed, None, 0)));
    assert_eq!(of(&note(added)), Some((Change::New, Some(SyncKind::Note), 1)));
    assert_eq!(of(&highlight), Some((Change::New, Some(SyncKind::Highlight), 1)));
    assert_eq!(preview.provider, ProviderId(DEFAULT_PROVIDER.to_owned()));
    assert_eq!(preview.excerpts(&[]).len(), 3);
    assert_eq!(preview.excerpts(&[note(added)]).len(), 2);
    let (drafts, sent) = (app.drafts(ml), app.sent().len());
    app.run(ml).expect("second");
    let again = app.sent().split_off(sent);
    assert_eq!(again.len(), 3);
    assert!(
        again
            .iter()
            .all(|text| !text.contains("vai embora") && !text.contains("igual"))
    );
    for old in drafts {
        assert!(app.drafts(ml).contains(&old), "drafts of earlier excerpts stay");
    }
}

#[test]
fn an_excluded_item_stays_pending_for_the_next_sync() {
    let app = App::new();
    let ml = app.world.study("ML");
    let left = app.world.note(ml, "Fora", "não agora");
    app.world.note(ml, "Dentro", "agora");
    let preview = app.preview(ml);
    let run = app.with(|sync| {
        sync.confirm(&preview.provider)?;
        sync.execute(ml, &preview, &[SourceRef::note(left)])
    });
    app.drive(ml, run.expect("execute").expect("run"));

    assert_eq!(app.sent().len(), 1);
    let next = app.preview(ml);
    assert_eq!(next.excerpts(&[]).len(), 1);
    assert_eq!(next.excerpts(&[])[0].source, SourceRef::note(left));
}

#[test]
fn a_book_sends_only_what_was_marked_or_written_about_it() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.highlight(ml, "a frase grifada", Some("o que eu pensei"));

    app.run(ml).expect("run");

    let sent = app.sent();
    assert_eq!(sent.len(), 1);
    for expected in ["a frase grifada", "o que eu pensei", "Livro Sintético", "Capítulo 1"] {
        assert!(sent[0].contains(expected), "{}", sent[0]);
    }
    assert!(!sent[0].contains("TEXTO-DO-LIVRO"));
}

#[test]
fn text_changed_between_the_preview_and_the_generation_is_not_sent() {
    let app = App::new();
    let ml = app.world.study("ML");
    let note = app.world.note(ml, "Nota", "versão vista na prévia");
    let preview = app.preview(ml);
    let run = app
        .with(|sync| {
            sync.confirm(&preview.provider)?;
            sync.execute(ml, &preview, &[])
        })
        .expect("execute")
        .expect("run");
    app.save(note, "versão nova");

    app.drive(ml, run);

    assert_eq!(app.sent().len(), 0);
    assert_eq!(app.states(ml, run), [(JobState::Cancelled, Some(Failure::SourceGone))]);
    assert_eq!(app.preview(ml).excerpts(&[]).len(), 1);
}

#[test]
fn nothing_is_sent_before_the_user_confirms_the_provider() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Nota", "texto");
    let preview = app.preview(ml);

    let refused = app.with(|sync| sync.execute(ml, &preview, &[]));

    assert_eq!(
        refused,
        Err(SyncError::ConsentNeeded(ProviderId(DEFAULT_PROVIDER.to_owned())))
    );
    assert_eq!(app.world.database.sync_queue().runs(ml).expect("runs"), []);
    assert!(app.sent().is_empty());
    app.run(ml).expect("run");
    assert_eq!(app.sent().len(), 1);
    let settings = SqliteSettings::new(app.world.database.clone());
    let other = TaskConfig {
        provider: ProviderId("outro".to_owned()),
        ..TaskConfig::default()
    };
    LlmConfig::new(&settings)
        .set(TaskKind::CardGeneration, other)
        .expect("config");
    app.world.note(ml, "Mais", "outro texto");
    let preview = app.preview(ml);
    let refused = app.with(|sync| sync.execute(ml, &preview, &[]));
    assert_eq!(refused, Err(SyncError::ConsentNeeded(ProviderId("outro".to_owned()))));
}

#[test]
fn an_archived_study_is_not_synced() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Nota", "texto");
    app.world.spaces(|spaces| spaces.archive(ml)).expect("archive");

    assert!(app.with(|sync| sync.preview(ml)).is_err());
    assert!(app.sent().is_empty());
}

#[test]
fn a_cancelled_run_stops_and_the_next_sync_takes_what_was_left() {
    let cancel = CancelToken::default();
    let token = cancel.clone();
    let app = App::answering(move |task| {
        token.cancel();
        one_card_per_excerpt(task)
    });
    let ml = app.world.study("ML");
    for n in 0..3 {
        app.world.note(ml, &format!("Nota {n}"), &format!("texto {n}"));
    }
    let preview = app.preview(ml);
    let run = app
        .with(|sync| {
            sync.confirm(&preview.provider)?;
            sync.execute(ml, &preview, &[])
        })
        .expect("execute")
        .expect("run");

    let progress = app
        .with(|sync| sync.drive(ml, run, &cancel, &mut |_| {}))
        .expect("drive");

    assert_eq!(app.sent().len(), 1);
    assert_eq!((progress.done, progress.pending, progress.cancelled), (1, 2, 0));
    app.with(|sync| sync.cancel(ml, run)).expect("cancel");
    let progress = app.with(|sync| sync.progress(ml, run)).expect("progress");
    assert_eq!((progress.done, progress.pending, progress.cancelled), (1, 0, 2));
    assert_eq!(app.preview(ml).excerpts(&[]).len(), 2);
}

#[test]
fn an_interrupted_run_is_recovered_and_resumed() {
    let app = App::new();
    let ml = app.world.study("ML");
    app.world.note(ml, "Nota", "texto");
    let preview = app.preview(ml);
    let run = app
        .with(|sync| {
            sync.confirm(&preview.provider)?;
            sync.execute(ml, &preview, &[])
        })
        .expect("execute")
        .expect("run");
    let queue = app.world.database.sync_queue();
    queue
        .claim(ml, run, OffsetDateTime::now_utc(), Duration::from_secs(600))
        .expect("claim")
        .expect("task");

    assert_eq!(app.with(|sync| sync.recover()).expect("recover"), 1);
    app.drive(ml, run);

    assert_eq!(app.states(ml, run), [(JobState::Done, None)]);
}
