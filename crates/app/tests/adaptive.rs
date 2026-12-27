#![cfg(test)]

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration as Took;

use adapter_fsrs::FsrsScheduler;
use adapter_sqlite::Database;
use app::{CardStudies, LogJournal};
use cards::{
    CardContent, CardRepository, Cards, Cause, Comparison, Due, Fitted, Level, LogEntry, ModelRepository, ModelTrainer,
    Ports, Queue, Rating, ReviewSequence, Scheduler, Scope, Studies, StudiesError, StudyState, TrainerError, Trial,
    UnitId,
};
use driving_desktop::tuning_host::{TuningCenter, TuningParts};
use kernel::{Clock, SpaceId};
use spaces::{SpaceKind, Spaces};
use tempfile::TempDir;
use testkit::{FakeClock, FakeTrainer, SequentialIds};
use time::macros::{datetime, offset};
use time::{Duration, OffsetDateTime};

struct OwnedStudies(Database, Arc<SequentialIds>);

impl Studies for OwnedStudies {
    fn state(&self, space: SpaceId) -> Result<StudyState, StudiesError> {
        CardStudies(Spaces::new(&self.0.spaces(), self.1.as_ref())).state(space)
    }

    fn active_studies(&self) -> Result<Vec<SpaceId>, StudiesError> {
        CardStudies(Spaces::new(&self.0.spaces(), self.1.as_ref())).active_studies()
    }
}

// Holds the comparison until released, so that the test can use the app meanwhile.
struct Gate {
    entered: Mutex<Sender<()>>,
    release: Mutex<Receiver<()>>,
    inner: FakeTrainer,
}

impl ModelTrainer for Gate {
    fn compare(&self, trial: Trial<'_>) -> Result<Comparison, TrainerError> {
        self.entered.lock().expect("sender").send(()).expect("entered");
        self.release
            .lock()
            .expect("receiver")
            .recv_timeout(Took::from_secs(60))
            .expect("release");
        self.inner.compare(trial)
    }

    fn fit(&self, sequences: &[ReviewSequence]) -> Result<Fitted, TrainerError> {
        self.inner.fit(sequences)
    }
}

// The comparison is scripted; the fitted model is one the real scheduler can use.
struct Scripted(Arc<FakeTrainer>);

impl ModelTrainer for Scripted {
    fn compare(&self, trial: Trial<'_>) -> Result<Comparison, TrainerError> {
        self.0.compare(trial)
    }

    fn fit(&self, _sequences: &[ReviewSequence]) -> Result<Fitted, TrainerError> {
        let mut model = FsrsScheduler.default_model();
        model.parameters[0] *= 2.0;
        Ok(Fitted {
            algorithm: model.algorithm,
            parameters: model.parameters,
        })
    }
}

struct World {
    dir: TempDir,
    database: Database,
    clock: Arc<FakeClock>,
    ids: Arc<SequentialIds>,
    trainer: Arc<FakeTrainer>,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&dir.path().join("brain.db")).expect("database");
        Self {
            dir,
            database,
            clock: Arc::new(FakeClock::new(datetime!(2026-03-01 12:00 UTC), offset!(UTC))),
            ids: Arc::new(SequentialIds::default()),
            trainer: Arc::new(FakeTrainer::default()),
        }
    }

    fn center_with(&self, trainer: Arc<dyn ModelTrainer>) -> TuningCenter {
        let log = adapter_system::FileLog::new(self.dir.path().join("logs"), 1 << 20, 2);
        TuningCenter::new(TuningParts {
            cards: Arc::new(self.database.cards()),
            models: Arc::new(self.database.models()),
            studies: Arc::new(OwnedStudies(self.database.clone(), self.ids.clone())),
            scheduler: Arc::new(FsrsScheduler),
            trainer,
            clock: self.clock.clone(),
            ids: self.ids.clone(),
            journal: Arc::new(LogJournal(log)),
        })
    }

    fn center(&self) -> TuningCenter {
        self.center_with(Arc::new(Scripted(self.trainer.clone())))
    }

    fn study(&self, name: &str) -> SpaceId {
        let repository = self.database.spaces();
        Spaces::new(&repository, self.ids.as_ref())
            .create(SpaceKind::Study, name)
            .expect("study")
            .id
    }

    fn cards<T>(&self, work: impl FnOnce(Cards<'_>) -> T) -> T {
        let (repository, models) = (self.database.cards(), self.database.models());
        let studies = OwnedStudies(self.database.clone(), self.ids.clone());
        let cards = Cards::new(Ports {
            repository: &repository,
            studies: &studies,
            scheduler: &FsrsScheduler,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        });
        work(cards.with_models(&models))
    }

    fn pass(&self, by: Duration) {
        self.clock.advance(by);
    }

    fn answer(&self, space: SpaceId, unit: UnitId, rating: Rating) -> LogEntry {
        self.cards(|cards| {
            let shown = cards.present(space, unit).expect("present");
            cards.answer(&shown, rating, Took::from_secs(3)).expect("answer")
        })
    }

    // Each card is answered three times, which scores two reviews, and is left scheduled in days.
    fn studied(&self, name: &str, cards: usize) -> (SpaceId, Vec<UnitId>) {
        let space = self.study(name);
        let units: Vec<UnitId> = (0..cards)
            .map(|number| {
                let content = CardContent::Basic {
                    front: format!("frente {number}"),
                    back: "verso".to_owned(),
                };
                let card = self.cards(|cards| cards.create(space, content, None)).expect("card");
                card.units().next().expect("unit")
            })
            .collect();
        for rating in [Rating::Again, Rating::Again, Rating::Good] {
            for &unit in &units {
                self.answer(space, unit, rating);
                self.pass(Duration::SECOND);
            }
            self.pass(Duration::minutes(11));
        }
        self.pass(Duration::days(20));
        (space, units)
    }

    fn queue(&self, space: SpaceId) -> Queue {
        self.cards(|cards| cards.queue(Scope::Study(space))).expect("queue")
    }

    fn dates(&self, space: SpaceId) -> Vec<(UnitId, Due)> {
        let states = self.database.cards().states(space).expect("states");
        states.into_iter().map(|(unit, state)| (unit, state.due)).collect()
    }

    fn history(&self, space: SpaceId) -> Vec<LogEntry> {
        self.database.cards().history(space).expect("history")
    }

    fn state_models(&self, space: SpaceId) -> Vec<String> {
        let states = self.database.cards().states(space).expect("states");
        let mut models: Vec<String> = states
            .into_iter()
            .map(|(_, state)| state.model.as_str().to_owned())
            .collect();
        models.sort();
        models.dedup();
        models
    }

    fn default_id(&self) -> String {
        FsrsScheduler.default_model().id.as_str().to_owned()
    }
}

#[test]
fn prazo_cumprido() {
    let world = World::new();
    let (french, units) = world.studied("Francês", 300);
    let (entered, waiting) = channel();
    let (release, gate) = channel();
    let trainer = Arc::new(Gate {
        entered: Mutex::new(entered),
        release: Mutex::new(gate),
        inner: FakeTrainer::default(),
    });
    let center = world.center_with(trainer);
    let background = {
        let center = center.clone();
        std::thread::spawn(move || center.run_due())
    };
    waiting.recv_timeout(Took::from_secs(60)).expect("training started");

    // The app goes on while the model is trained: no transaction is open.
    assert!(center.busy());
    world.answer(french, units[0], Rating::Good);
    release.send(()).expect("release");
    assert_eq!(background.join().expect("evaluated"), 1);

    assert!(!center.busy());
    world.pass(Duration::days(29));
    assert_eq!(center.run_due(), 0);
    world.pass(Duration::days(1));
    let again = {
        let center = center.clone();
        std::thread::spawn(move || center.run_due())
    };
    waiting.recv_timeout(Took::from_secs(60)).expect("second training");
    release.send(()).expect("release");
    assert_eq!(again.join().expect("evaluated"), 1);
    assert_eq!(world.database.models().evaluations(french).expect("kept").len(), 2);
}

#[test]
fn candidato_melhor() {
    let world = World::new();
    let (french, _) = world.studied("Francês", 300);
    world.trainer.general_wins();
    let now = world.clock.now_utc();

    assert_eq!(world.center().run_due(), 1);

    let reopened = Database::open(&world.dir.path().join("brain.db")).expect("reopen");
    let evaluations = reopened.models().evaluations(french).expect("evaluations");
    let [evaluation] = &evaluations[..] else {
        panic!("{evaluations:?}");
    };
    assert!((evaluation.at - now).abs() < Duration::SECOND);
    assert_eq!((evaluation.training, evaluation.validation), (480, 120));
    assert!(evaluation.comparison.general.difference.high < 0.0);
    let activations = reopened.models().activations().expect("activations");
    let [activation] = &activations[..] else {
        panic!("{activations:?}");
    };
    assert_eq!(
        (activation.cause, activation.version.level),
        (Cause::Evaluation, Level::General)
    );
    assert_eq!(evaluation.activated, Some(activation.version.model.id.clone()));
    assert_eq!(world.state_models(french), [activation.version.model.id.as_str()]);
}

#[test]
fn diferenca_inconclusiva() {
    let world = World::new();
    let (french, _) = world.studied("Francês", 300);
    world.trainer.better_by_chance();

    assert_eq!(world.center().run_due(), 1);

    let evaluations = world.database.models().evaluations(french).expect("evaluations");
    assert_eq!(evaluations.len(), 1);
    assert_eq!(evaluations[0].activated, None);
    assert_eq!(world.database.models().activations().expect("activations"), []);
    assert_eq!(world.state_models(french), [world.default_id()]);
}

#[test]
fn ativacao_com_cards_agendados() {
    let world = World::new();
    let (french, units) = world.studied("Francês", 300);
    assert_eq!(units.len(), 300);
    world.trainer.study_wins();
    let (queue, dates) = (world.queue(french), world.dates(french));
    assert!(!queue.items.is_empty());

    assert_eq!(world.center().run_due(), 1);

    assert_eq!(world.queue(french), queue);
    assert_eq!(world.dates(french), dates);
    assert_ne!(world.state_models(french), [world.default_id()]);
}

#[test]
fn reverter() {
    let world = World::new();
    let (french, units) = world.studied("Francês", 300);
    world.trainer.study_wins();
    let (queue, history) = (world.queue(french), world.history(french));
    let center = world.center();
    assert_eq!(center.run_due(), 1);
    assert_ne!(world.state_models(french), [world.default_id()]);

    center
        .tuning()
        .restore(french, &FsrsScheduler.default_model().id)
        .expect("restore");

    assert_eq!(world.queue(french), queue);
    assert_eq!(world.history(french), history);
    assert_eq!(world.state_models(french), [world.default_id()]);
    let next = world.answer(french, units[0], Rating::Good);
    assert!(format!("{next:?}").contains(&world.default_id()));
}

#[test]
fn a_ativacao_interrompida_se_recompoe_ao_abrir() {
    let world = World::new();
    let (french, _) = world.studied("Francês", 40);
    let mut version = world.center().tuning().active(french).expect("active");
    let previous = version.clone();
    version.level = Level::Study;
    version.model.id = "fsrs-7/estudo/novo".parse().expect("id");
    version.model.parameters[0] *= 2.0;
    let activation = cards::Activation {
        space: french,
        at: OffsetDateTime::UNIX_EPOCH,
        cause: Cause::Evaluation,
        version,
        previous,
    };
    world.database.models().activate(&activation).expect("activation");
    assert_eq!(world.state_models(french), [world.default_id()]);

    world.center().recover();

    assert_eq!(world.state_models(french), ["fsrs-7/estudo/novo"]);
}

#[test]
fn um_treino_que_falha_nao_entra_em_ciclo_nem_cria_avaliacao() {
    let world = World::new();
    let (french, _) = world.studied("Francês", 300);
    world.trainer.fails();

    assert_eq!(world.center().run_due(), 0);
    assert_eq!(world.center().run_due(), 0);

    assert_eq!(world.trainer.trials().len(), 1);
    assert_eq!(world.database.models().evaluations(french).expect("none"), []);
    world.pass(Duration::DAY);
    world.center().run_due();
    assert_eq!(world.trainer.trials().len(), 2);
}

#[test]
fn a_troca_dos_dados_espera_o_treino_e_o_impede_de_comecar() {
    let world = World::new();
    world.studied("Francês", 300);
    let (entered, waiting) = channel();
    let (release, gate) = channel();
    let center = world.center_with(Arc::new(Gate {
        entered: Mutex::new(entered),
        release: Mutex::new(gate),
        inner: FakeTrainer::default(),
    }));
    let background = {
        let center = center.clone();
        std::thread::spawn(move || center.run_due())
    };
    waiting.recv_timeout(Took::from_secs(60)).expect("training started");
    assert!(center.hold().is_none());
    release.send(()).expect("release");
    background.join().expect("evaluated");

    world.pass(Duration::days(31));
    let hold = center.hold().expect("idle");
    assert_eq!(center.run_due(), 0);
    drop(hold);
    center.shutdown();
    assert_eq!(center.run_due(), 0);
}
