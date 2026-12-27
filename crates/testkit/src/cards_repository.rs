use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cards::{
    Card, CardRepository, CardRepositoryError, CardState, Commit, Entry, LogEntry, MemoryModel, ModelId, StudyDay,
    StudyOptions, UnitId,
};
use kernel::{CardId, ReviewId, SpaceId};

type Outcome<T> = Result<T, CardRepositoryError>;

#[derive(Debug, Default)]
struct State {
    cards: BTreeMap<CardId, Card>,
    options: BTreeMap<SpaceId, StudyOptions>,
    states: BTreeMap<UnitId, (SpaceId, CardState)>,
    models: BTreeMap<ModelId, MemoryModel>,
    log: Vec<LogEntry>,
}

impl State {
    fn seq(&self, unit: UnitId) -> u64 {
        self.log.iter().filter(|entry| entry.unit == unit).count() as u64
    }

    fn undone(&self) -> BTreeSet<ReviewId> {
        self.log
            .iter()
            .filter_map(|entry| match entry.entry {
                Entry::Undo { answer } => Some(answer),
                Entry::Answer(_) => None,
            })
            .collect()
    }

    fn owned(&self, space: SpaceId, card: CardId) -> bool {
        self.cards.get(&card).is_some_and(|card| card.space == space)
    }

    fn keep(&mut self, model: &MemoryModel) -> Outcome<()> {
        let stored = self.models.entry(model.id.clone()).or_insert_with(|| model.clone());
        if stored != model {
            return Err(CardRepositoryError::Storage(
                "o modelo já existe com outros parâmetros".to_owned(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone)]
pub struct InMemoryCards {
    state: Arc<Mutex<State>>,
}

impl InMemoryCards {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl CardRepository for InMemoryCards {
    fn insert(&self, card: &Card) -> Outcome<()> {
        let mut state = self.lock();
        if state.cards.contains_key(&card.id) {
            return Err(CardRepositoryError::DuplicateId);
        }
        state.cards.insert(card.id, card.clone());
        Ok(())
    }

    fn update(&self, card: &Card, expected: u64) -> Outcome<()> {
        let mut state = self.lock();
        let stored = state
            .cards
            .get_mut(&card.id)
            .filter(|stored| stored.space == card.space);
        let stored = stored.ok_or(CardRepositoryError::NotFound)?;
        if stored.revision != expected {
            return Err(CardRepositoryError::Conflict);
        }
        *stored = Card {
            source: stored.source.clone(),
            created_at: stored.created_at,
            ..card.clone()
        };
        Ok(())
    }

    fn find(&self, space: SpaceId, id: CardId) -> Outcome<Option<Card>> {
        Ok(self.lock().cards.get(&id).filter(|card| card.space == space).cloned())
    }

    fn cards(&self, space: SpaceId) -> Outcome<Vec<Card>> {
        let state = self.lock();
        let owned = state.cards.values();
        let mut cards: Vec<Card> = owned
            .filter(|card| card.space == space && card.deleted_at.is_none())
            .cloned()
            .collect();
        cards.sort_by_key(|card| (card.created_at, card.id));
        Ok(cards)
    }

    fn options(&self, space: SpaceId) -> Outcome<Option<StudyOptions>> {
        Ok(self.lock().options.get(&space).copied())
    }

    fn set_options(&self, space: SpaceId, options: StudyOptions) -> Outcome<()> {
        self.lock().options.insert(space, options);
        Ok(())
    }

    fn states(&self, space: SpaceId) -> Outcome<Vec<(UnitId, CardState)>> {
        let state = self.lock();
        Ok(state
            .states
            .iter()
            .filter(|(_, (owner, _))| *owner == space)
            .map(|(unit, (_, card))| (*unit, card.clone()))
            .collect())
    }

    fn state(&self, space: SpaceId, unit: UnitId) -> Outcome<Option<CardState>> {
        let state = self.lock();
        let found = state.states.get(&unit).filter(|(owner, _)| *owner == space);
        Ok(found.map(|(_, card)| card.clone()))
    }

    fn unit_history(&self, space: SpaceId, unit: UnitId) -> Outcome<Vec<LogEntry>> {
        let mut history = self.history(space)?;
        history.retain(|entry| entry.unit == unit);
        Ok(history)
    }

    fn history(&self, space: SpaceId) -> Outcome<Vec<LogEntry>> {
        let state = self.lock();
        Ok(state.log.iter().filter(|entry| entry.space == space).cloned().collect())
    }

    fn introduced(&self, space: SpaceId, day: StudyDay) -> Outcome<BTreeSet<UnitId>> {
        let state = self.lock();
        Ok(state
            .log
            .iter()
            .filter(|entry| entry.space == space && entry.study_day == day)
            .filter(|entry| matches!(&entry.entry, Entry::Answer(answer) if answer.previous.is_none()))
            .map(|entry| entry.unit)
            .collect())
    }

    fn latest_answer(&self, spaces: &[SpaceId]) -> Outcome<Option<LogEntry>> {
        let state = self.lock();
        let undone = state.undone();
        Ok(state
            .log
            .iter()
            .rev()
            .find(|entry| {
                matches!(entry.entry, Entry::Answer(_)) && spaces.contains(&entry.space) && !undone.contains(&entry.id)
            })
            .cloned())
    }

    fn record(&self, commit: Commit<'_>) -> Outcome<()> {
        let mut state = self.lock();
        let entry = commit.entry;
        if !state.owned(entry.space, entry.unit.card) {
            return Err(CardRepositoryError::NotFound);
        }
        if state.log.iter().any(|stored| stored.id == entry.id) {
            return Err(CardRepositoryError::DuplicateId);
        }
        let changed = commit
            .card_revision
            .is_some_and(|revision| state.cards[&entry.unit.card].revision != revision);
        if changed || entry.seq != state.seq(entry.unit) + 1 {
            return Err(CardRepositoryError::Conflict);
        }
        state.keep(commit.model)?;
        state.log.push(entry.clone());
        match commit.state {
            Some(card) => state.states.insert(entry.unit, (entry.space, card.clone())),
            None => state.states.remove(&entry.unit),
        };
        Ok(())
    }

    fn save_state(&self, space: SpaceId, unit: UnitId, seq: u64, card: &CardState, model: &MemoryModel) -> Outcome<()> {
        let mut state = self.lock();
        if !state.owned(space, unit.card) {
            return Err(CardRepositoryError::NotFound);
        }
        if state.seq(unit) != seq {
            return Err(CardRepositoryError::Conflict);
        }
        state.keep(model)?;
        state.states.insert(unit, (space, card.clone()));
        Ok(())
    }
}
