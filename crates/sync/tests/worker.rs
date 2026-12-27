#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use cards::{CardContent, CardDraft, DraftInbox, DraftRepository, DraftState, Proposal, Reason};
use kernel::{IdGenerator, NoteId, SettingError, SettingStore, Sha256, SourceRef, SpaceId, SyncRunId};
use sync::{
    CancelToken, CardGenerator, CardOutput, CardTask, ExcerptError, ExcerptRef, ExcerptSource, Failure, JobState,
    LlmConfig, ProviderError, ProviderId, Providers, Step, SyncError, SyncRepository, TaskConfig, TaskKind,
    UntrustedText, Worker, WorkerPorts,
};
use testkit::{
    Behavior, FakeClock, FakeProvider, FakeSpaces, InMemoryCards, InMemoryDrafts, InMemoryOrigins, SequentialIds,
};
use time::macros::{datetime, offset};

#[derive(Default)]
struct Settings(Mutex<BTreeMap<String, String>>);

impl SettingStore for Settings {
    fn get(&self, key: &str) -> Result<Option<String>, SettingError> {
        Ok(self.0.lock().expect("settings").get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SettingError> {
        let mut settings = self.0.lock().expect("settings");
        settings.insert(key.to_owned(), value.to_owned());
        Ok(())
    }
}

#[derive(Default)]
struct Notes(Mutex<Vec<(SpaceId, ExcerptRef, String)>>);

impl ExcerptSource for Notes {
    fn text(&self, space: SpaceId, excerpt: &ExcerptRef) -> Result<Option<UntrustedText>, ExcerptError> {
        let notes = self.0.lock().expect("notes");
        Ok(notes
            .iter()
            .find(|(owner, known, _)| *owner == space && known == excerpt)
            .map(|(_, _, text)| UntrustedText::new(text.clone())))
    }
}

struct Desk {
    spaces: FakeSpaces,
    store: InMemoryDrafts,
    origins: InMemoryOrigins,
    notes: Notes,
    settings: Settings,
    provider: Arc<FakeProvider>,
    providers: Providers,
    clock: FakeClock,
    ids: SequentialIds,
}

impl Desk {
    fn new() -> Self {
        let cards = InMemoryCards::default();
        let provider = Arc::new(FakeProvider::default());
        let mut providers = Providers::default();
        providers.register_cards("claude-code", provider.clone());
        Self {
            spaces: FakeSpaces::default(),
            store: InMemoryDrafts::new(cards),
            origins: InMemoryOrigins::default(),
            notes: Notes::default(),
            settings: Settings::default(),
            provider,
            providers,
            clock: FakeClock::new(datetime!(2026-03-10 12:00 UTC), offset!(-3)),
            ids: SequentialIds::default(),
        }
    }

    fn worker(&self) -> Worker<'_> {
        Worker::new(WorkerPorts {
            queue: &self.store,
            inbox: &self.store,
            studies: &self.spaces,
            origins: &self.origins,
            excerpts: &self.notes,
            providers: &self.providers,
            config: LlmConfig::new(&self.settings),
            clock: &self.clock,
            ids: &self.ids,
            meaning: None,
        })
    }

    fn excerpt(&self, space: SpaceId, text: &str) -> ExcerptRef {
        let excerpt = ExcerptRef {
            source: SourceRef::note(NoteId::from(self.ids.next_id())),
            hash: Sha256::from_bytes([5; 32]),
        };
        let mut notes = self.notes.0.lock().expect("notes");
        notes.push((space, excerpt.clone(), text.to_owned()));
        excerpt
    }

    fn queued(&self, space: SpaceId, excerpts: &[ExcerptRef]) -> SyncRunId {
        self.worker().enqueue(space, excerpts).expect("enqueue").expect("run")
    }

    fn next(&self, space: SpaceId, run: SyncRunId) -> Step {
        self.worker()
            .run_next(space, run, &CancelToken::default())
            .expect("step")
    }

    fn states(&self, space: SpaceId, run: SyncRunId) -> Vec<(JobState, Option<Failure>)> {
        let tasks = self.store.run(space, run).expect("run").tasks;
        tasks.iter().map(|task| (task.state, task.failure)).collect()
    }

    fn drafts(&self, space: SpaceId) -> Vec<CardDraft> {
        self.store.drafts(space).expect("drafts")
    }
}

fn answer(front: &str) -> Behavior {
    let response = format!(r#"{{"cards":[{{"type":"basic","front":"{front}","back":"r"}}]}}"#);
    Behavior::Answer(response.into_bytes())
}

#[test]
fn grava_os_rascunhos_do_trecho_com_a_origem_dele() {
    let desk = Desk::new();
    let ml = desk.spaces.study("ML");
    let excerpt = desk.excerpt(ml, "texto da nota");
    let run = desk.queued(ml, std::slice::from_ref(&excerpt));
    desk.provider.push(Behavior::Answer(
        br#"{"cards":[{"type":"basic","front":"a?","back":"r"},{"type":"basic","front":"","back":"r"}]}"#.to_vec(),
    ));

    let Step::Completed(submission) = desk.next(ml, run) else {
        panic!("not completed");
    };

    assert_eq!((submission.accepted.len(), submission.rejected.len()), (1, 1));
    assert_eq!(submission.rejected[0].rejection.reason, Reason::Empty);
    let drafts = desk.drafts(ml);
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].source(), &excerpt.source);
    assert_eq!(drafts[0].record().excerpt, Some(excerpt.hash));
    assert_eq!(drafts[0].state(), DraftState::Proposed);
    assert_eq!(desk.states(ml, run), [(JobState::Done, None)]);
    let task = &desk.provider.card_tasks()[0];
    assert_eq!((task.space, task.run, task.attempt), (ml, run, 1));
    assert_eq!(task.excerpt.text.as_data(), "texto da nota");
    assert_eq!(task.config, TaskConfig::default());
    assert_eq!(desk.next(ml, run), Step::Idle);
    assert_eq!(desk.worker().enqueue(ml, &[excerpt]).expect("again"), None);
}

#[test]
fn cota_esgotada_para_a_execucao_e_retomar_nao_repete_os_prontos() {
    let desk = Desk::new();
    let ml = desk.spaces.study("ML");
    let excerpts = [
        desk.excerpt(ml, "um"),
        desk.excerpt(ml, "dois"),
        desk.excerpt(ml, "três"),
    ];
    let run = desk.queued(ml, &excerpts);
    desk.provider.push(answer("um?"));
    desk.provider.push(Behavior::OutOfQuota);

    assert!(matches!(desk.next(ml, run), Step::Completed(_)));
    assert_eq!(desk.next(ml, run), Step::Stopped(Failure::Quota));
    assert_eq!(desk.next(ml, run), Step::Idle);

    let held = (JobState::Pending, Some(Failure::Quota));
    assert_eq!(desk.states(ml, run), [(JobState::Done, None), held, held]);
    assert_eq!(desk.drafts(ml).len(), 1);
    desk.store
        .resume(ml, run, datetime!(2026-03-11 12:00 UTC))
        .expect("resume");
    desk.provider.push(answer("dois?"));
    desk.provider.push(answer("três?"));
    assert!(matches!(desk.next(ml, run), Step::Completed(_)));
    assert!(matches!(desk.next(ml, run), Step::Completed(_)));
    assert_eq!(desk.drafts(ml).len(), 3);
    assert_eq!(desk.provider.card_tasks().len(), 4);
}

#[test]
fn falhas_de_uma_tarefa_a_deixam_pendente_sem_gravar_nada() {
    let cases = [
        (Behavior::Hang, Failure::TimedOut),
        (Behavior::Answer(b"desculpe".to_vec()), Failure::InvalidResponse),
        (Behavior::Answer(br#"{"cartoes":[]}"#.to_vec()), Failure::OffSchema),
        (Behavior::Answer(vec![b' '; 300 * 1024]), Failure::TooLarge),
    ];
    for (behavior, failure) in cases {
        let desk = Desk::new();
        let ml = desk.spaces.study("ML");
        let config = TaskConfig {
            timeout: Duration::from_secs(10),
            ..TaskConfig::default()
        };
        desk.settings_of(config);
        let run = desk.queued(ml, &[desk.excerpt(ml, "um"), desk.excerpt(ml, "dois")]);
        desk.provider.push(behavior);
        desk.provider.push(answer("segue?"));

        assert_eq!(desk.next(ml, run), Step::Held(failure));
        assert!(matches!(desk.next(ml, run), Step::Completed(_)));

        assert_eq!(
            desk.states(ml, run),
            [(JobState::Pending, Some(failure)), (JobState::Done, None)]
        );
        assert_eq!(desk.drafts(ml).len(), 1);
    }
}

impl Desk {
    fn settings_of(&self, config: TaskConfig) {
        LlmConfig::new(&self.settings)
            .set(TaskKind::CardGeneration, config)
            .expect("config");
    }
}

#[test]
fn provedor_desconhecido_nao_chama_outro() {
    let desk = Desk::new();
    let ml = desk.spaces.study("ML");
    let run = desk.queued(ml, &[desk.excerpt(ml, "um")]);
    desk.settings_of(TaskConfig {
        provider: ProviderId("outro".to_owned()),
        ..TaskConfig::default()
    });

    assert_eq!(desk.next(ml, run), Step::Stopped(Failure::UnknownProvider));

    assert!(desk.provider.card_tasks().is_empty());
    assert_eq!(
        desk.states(ml, run),
        [(JobState::Pending, Some(Failure::UnknownProvider))]
    );
}

#[test]
fn cancelar_daqui_interrompe_a_chamada_e_a_tarefa_volta_a_fila() {
    let desk = Desk::new();
    let ml = desk.spaces.study("ML");
    let run = desk.queued(ml, &[desk.excerpt(ml, "um")]);
    desk.provider.push(Behavior::Hang);
    let token = CancelToken::default();
    let other = token.clone();
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        other.cancel();
    });

    let step = desk.worker().run_next(ml, run, &token).expect("step");

    canceller.join().expect("canceller");
    assert_eq!(step, Step::Interrupted);
    assert_eq!(desk.states(ml, run), [(JobState::Pending, None)]);
    let step = desk.worker().run_next(ml, run, &token).expect("step");
    assert_eq!(step, Step::Interrupted);
    assert_eq!(desk.provider.card_tasks().len(), 1);
}

struct CancelsRun {
    store: InMemoryDrafts,
}

impl CardGenerator for CancelsRun {
    fn generate(&self, task: &CardTask, _cancel: &CancelToken) -> Result<CardOutput, ProviderError> {
        let at = datetime!(2026-03-10 12:00 UTC);
        self.store.cancel(task.space, task.run, at).expect("cancel");
        Ok(CardOutput::Cards(vec![CardContent::Basic {
            front: "tarde?".to_owned(),
            back: "r".to_owned(),
        }]))
    }
}

#[test]
fn execucao_cancelada_durante_a_chamada_nao_grava_o_resultado() {
    let mut desk = Desk::new();
    let ml = desk.spaces.study("ML");
    let provider = Arc::new(CancelsRun {
        store: desk.store.clone(),
    });
    desk.providers.register_cards("claude-code", provider);
    let run = desk.queued(ml, &[desk.excerpt(ml, "um")]);

    assert_eq!(desk.next(ml, run), Step::Lost);

    assert!(desk.store.shelf(ml).expect("shelf").drafts.is_empty());
}

struct ProposesThroughTools {
    store: InMemoryDrafts,
    fails: bool,
}

impl CardGenerator for ProposesThroughTools {
    fn generate(&self, task: &CardTask, _cancel: &CancelToken) -> Result<CardOutput, ProviderError> {
        let proposal = Proposal {
            content: CardContent::Basic {
                front: "pela ferramenta?".to_owned(),
                back: "r".to_owned(),
            },
            source: None,
        };
        let generation = cards::Generation::Excerpt {
            ticket: cards::Ticket {
                run: task.run,
                item: task.item,
                attempt: task.attempt,
            },
            source: task.excerpt.source.clone(),
            hash: task.excerpt.hash,
        };
        let ids = SequentialIds::default();
        let mut drafts = Vec::new();
        self.store
            .add(task.space, &mut |_| {
                drafts = vec![staged(&ids, task.space, &generation, &proposal)];
                drafts.clone()
            })
            .expect("staged");
        if self.fails {
            return Err(ProviderError::Failed);
        }
        Ok(CardOutput::Delegated)
    }
}

fn staged(ids: &SequentialIds, space: SpaceId, generation: &cards::Generation, proposal: &Proposal) -> CardDraft {
    let cards::Generation::Excerpt { ticket, source, hash } = generation else {
        panic!("excerpt generation");
    };
    let at = datetime!(2026-03-10 12:00 UTC);
    CardDraft::restore(cards::DraftRecord {
        id: ids.next_id().into(),
        space,
        state: DraftState::Proposed,
        proposed: proposal.content.clone(),
        content: proposal.content.clone(),
        source: source.clone(),
        excerpt: Some(*hash),
        ticket: Some(*ticket),
        card: None,
        created_at: at,
        updated_at: at,
        revision: 1,
    })
}

#[test]
fn rascunhos_pelas_ferramentas_valem_so_se_a_tarefa_terminar() {
    for (fails, visible) in [(false, 1), (true, 0)] {
        let mut desk = Desk::new();
        let ml = desk.spaces.study("ML");
        let provider = Arc::new(ProposesThroughTools {
            store: desk.store.clone(),
            fails,
        });
        desk.providers.register_cards("claude-code", provider);
        let run = desk.queued(ml, &[desk.excerpt(ml, "um")]);

        let step = desk.next(ml, run);

        assert_eq!(matches!(step, Step::Completed(_)), !fails);
        assert_eq!(desk.drafts(ml).len(), visible);
        assert_eq!(desk.store.shelf(ml).expect("shelf").drafts.len(), visible);
    }
}

#[test]
fn trecho_que_sumiu_nao_vai_ao_provedor_e_estudo_arquivado_nao_envia() {
    let desk = Desk::new();
    let ml = desk.spaces.study("ML");
    let gone = desk.excerpt(ml, "um");
    let run = desk.queued(ml, &[gone]);
    desk.notes.0.lock().expect("notes").clear();

    assert_eq!(desk.next(ml, run), Step::Dropped(Failure::SourceGone));
    assert_eq!(desk.states(ml, run), [(JobState::Cancelled, Some(Failure::SourceGone))]);

    let run = desk.queued(ml, &[desk.excerpt(ml, "dois")]);
    desk.spaces.archive(ml);
    let refused = desk.worker().run_next(ml, run, &CancelToken::default());
    assert!(matches!(
        refused,
        Err(SyncError::Cards(cards::CardError::SpaceArchived))
    ));
    assert!(desk.provider.card_tasks().is_empty());
}

#[test]
fn estudo_ligado_nao_recebe_nem_fornece_nada() {
    let desk = Desk::new();
    let (ml, statistics) = (desk.spaces.study("ML"), desk.spaces.study("Estatística"));
    desk.spaces.link(ml, statistics);
    let other = desk.excerpt(statistics, "segredo de estatística");
    let run = desk.queued(ml, &[other]);

    assert_eq!(desk.next(ml, run), Step::Dropped(Failure::SourceGone));

    assert!(desk.provider.card_tasks().is_empty());
    assert!(desk.store.shelf(statistics).expect("shelf").drafts.is_empty());
}
