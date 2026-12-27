#![cfg(test)]

mod common;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use cards::{
    Card, CardRepository, CardRepositoryError, CardState, Cards, Commit, LogEntry, MemoryModel, Ports, StudyDay,
    StudyOptions, UnitId,
};
use common::World;
use kernel::{CardId, SpaceId};
use testkit::{FakeScheduler, InMemoryModels};

type Outcome<T> = Result<T, CardRepositoryError>;

// Counts the reads that cross units, the ones that grow with the history of a study.
struct Counting<'a> {
    inner: &'a dyn CardRepository,
    reads: AtomicUsize,
}

impl CardRepository for Counting<'_> {
    fn insert(&self, card: &Card) -> Outcome<()> {
        self.inner.insert(card)
    }
    fn update(&self, card: &Card, expected: u64) -> Outcome<()> {
        self.inner.update(card, expected)
    }
    fn find(&self, space: SpaceId, id: CardId) -> Outcome<Option<Card>> {
        self.inner.find(space, id)
    }
    fn cards(&self, space: SpaceId) -> Outcome<Vec<Card>> {
        self.inner.cards(space)
    }
    fn options(&self, space: SpaceId) -> Outcome<Option<StudyOptions>> {
        self.inner.options(space)
    }
    fn set_options(&self, space: SpaceId, options: StudyOptions) -> Outcome<()> {
        self.inner.set_options(space, options)
    }
    fn states(&self, space: SpaceId) -> Outcome<Vec<(UnitId, CardState)>> {
        self.inner.states(space)
    }
    fn state(&self, space: SpaceId, unit: UnitId) -> Outcome<Option<CardState>> {
        self.inner.state(space, unit)
    }
    fn unit_history(&self, space: SpaceId, unit: UnitId) -> Outcome<Vec<LogEntry>> {
        self.inner.unit_history(space, unit)
    }
    fn history(&self, space: SpaceId) -> Outcome<Vec<LogEntry>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.history(space)
    }
    fn introduced(&self, space: SpaceId, day: StudyDay) -> Outcome<BTreeSet<UnitId>> {
        self.inner.introduced(space, day)
    }
    fn latest_answer(&self, spaces: &[SpaceId]) -> Outcome<Option<LogEntry>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.latest_answer(spaces)
    }
    fn record(&self, commit: Commit<'_>) -> Outcome<()> {
        self.inner.record(commit)
    }
    fn save_state(
        &self,
        space: SpaceId,
        unit: UnitId,
        seq: u64,
        state: &CardState,
        model: &MemoryModel,
    ) -> Outcome<()> {
        self.inner.save_state(space, unit, seq, state, model)
    }
}

#[test]
fn sem_nenhuma_ativacao_mostrar_um_card_nao_le_o_historico_do_estudo() {
    let world = World::new();
    let space = world.spaces.study("Francês");
    let card = world.basic(space, "frente");
    let unit = card.units().next().expect("unit");
    let models = InMemoryModels::default();
    let repository = Counting {
        inner: &world.repository,
        reads: AtomicUsize::new(0),
    };
    let cards = Cards::new(Ports {
        repository: &repository,
        studies: &world.spaces,
        scheduler: &FakeScheduler,
        clock: &world.clock,
        ids: &world.ids,
    })
    .with_models(&models);

    cards.present(space, unit).expect("present");

    assert_eq!(repository.reads.load(Ordering::Relaxed), 0);
}
