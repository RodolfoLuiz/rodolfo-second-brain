use std::collections::{HashMap, HashSet};
use std::time::Duration;

use kernel::{CardId, Clock, IdGenerator, ReviewId, SourceRef, SpaceId};
use time::OffsetDateTime;

use crate::tuning::resolve;
use crate::{
    Answer, Card, CardContent, CardError, CardRepository, CardRepositoryError, CardState, Commit, Due, Entry, Interval,
    LogEntry, MemoryModel, ModelRepository, Observed, Presentation, Queue, QueueItem, Rating, Scheduler, Scope, Stats,
    Studies, StudyDay, StudyOptions, StudyState, TuningError, UnitId, next_rollover, plan, replay,
};

const PRESENTATION_LIMIT: time::Duration = time::Duration::hours(1);

// Instants are kept to the millisecond, the precision they are stored with.
pub(crate) fn now(clock: &dyn Clock) -> OffsetDateTime {
    let now = clock.now_utc();
    now.replace_nanosecond(now.nanosecond() / 1_000_000 * 1_000_000)
        .unwrap_or(now)
}

#[derive(Clone, Copy)]
pub struct Ports<'a> {
    pub repository: &'a dyn CardRepository,
    pub studies: &'a dyn Studies,
    pub scheduler: &'a dyn Scheduler,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Cards<'a> {
    ports: Ports<'a>,
    models: Option<&'a dyn ModelRepository>,
}

impl<'a> Cards<'a> {
    pub fn new(ports: Ports<'a>) -> Self {
        Self { ports, models: None }
    }

    // Without it, answers use the default model.
    pub fn with_models(self, models: &'a dyn ModelRepository) -> Self {
        Self {
            models: Some(models),
            ..self
        }
    }

    pub fn create(&self, space: SpaceId, content: CardContent, source: Option<SourceRef>) -> Result<Card, CardError> {
        self.writable(space)?;
        content.validate()?;
        let now = self.now();
        let card = Card {
            id: CardId::from(self.ports.ids.next_id()),
            space,
            content,
            source,
            suspended: false,
            created_at: now,
            updated_at: now,
            deleted_at: None,
            revision: 1,
        };
        self.ports.repository.insert(&card)?;
        Ok(card)
    }

    // Faces that the new content drops keep their history and state, and resume if they return.
    pub fn edit(&self, space: SpaceId, id: CardId, revision: u64, content: CardContent) -> Result<Card, CardError> {
        content.validate()?;
        self.change(space, id, revision, |card| card.content = content)
    }

    pub fn set_suspended(&self, space: SpaceId, id: CardId, revision: u64, on: bool) -> Result<Card, CardError> {
        self.change(space, id, revision, |card| card.suspended = on)
    }

    pub fn delete(&self, space: SpaceId, id: CardId, revision: u64) -> Result<(), CardError> {
        let now = self.now();
        self.change(space, id, revision, |card| card.deleted_at = Some(now))?;
        Ok(())
    }

    pub fn card(&self, space: SpaceId, id: CardId) -> Result<Card, CardError> {
        self.readable(space)?;
        self.held(space, id)
    }

    pub fn list(&self, space: SpaceId) -> Result<Vec<Card>, CardError> {
        self.readable(space)?;
        Ok(self.ports.repository.cards(space)?)
    }

    pub fn options(&self, space: SpaceId) -> Result<StudyOptions, CardError> {
        self.readable(space)?;
        Ok(self.ports.repository.options(space)?.unwrap_or_default())
    }

    pub fn set_options(&self, space: SpaceId, options: StudyOptions) -> Result<(), CardError> {
        self.writable(space)?;
        Ok(self.ports.repository.set_options(space, options)?)
    }

    pub fn queue(&self, scope: Scope) -> Result<Queue, CardError> {
        let spaces = self.in_scope(scope)?;
        let now = self.now();
        let today = StudyDay::of(self.ports.clock, now);
        let mut steps = Vec::new();
        let mut reviews = Vec::new();
        let mut fresh = Vec::new();
        let mut waiting: Option<OffsetDateTime> = None;
        for space in spaces {
            let options = self.ports.repository.options(space)?.unwrap_or_default();
            let states: HashMap<UnitId, CardState> = self.ports.repository.states(space)?.into_iter().collect();
            let introduced = self.ports.repository.introduced(space, today)?;
            let mut quota = (options.new_per_day as usize).saturating_sub(introduced.len());
            for card in self.ports.repository.cards(space)? {
                if card.suspended {
                    continue;
                }
                for unit in card.units() {
                    let item = QueueItem { space, unit };
                    match states.get(&unit).map(|state| state.due) {
                        Some(Due::At(due)) if due <= now => steps.push((due, unit, item)),
                        Some(Due::At(due)) => waiting = Some(waiting.map_or(due, |other| other.min(due))),
                        Some(Due::Day(day)) if day <= today => reviews.push((day, unit, item)),
                        Some(Due::Day(_)) => {}
                        None if introduced.contains(&unit) => fresh.push((card.created_at, unit, item)),
                        None if quota > 0 => {
                            quota -= 1;
                            fresh.push((card.created_at, unit, item));
                        }
                        None => {}
                    }
                }
            }
        }
        steps.sort_by_key(|(due, unit, _)| (*due, *unit));
        reviews.sort_by_key(|(day, unit, _)| (*day, *unit));
        fresh.sort_by_key(|(created, unit, _)| (*created, *unit));
        let items = steps
            .into_iter()
            .map(|(_, _, item)| item)
            .chain(reviews.into_iter().map(|(_, _, item)| item))
            .chain(fresh.into_iter().map(|(_, _, item)| item))
            .collect();
        Ok(Queue {
            items,
            next_step_at: waiting,
        })
    }

    // The review is dated here, so the intervals shown are exactly the ones `answer` applies.
    pub fn present(&self, space: SpaceId, unit: UnitId) -> Result<Presentation, CardError> {
        self.writable(space)?;
        let card = self.held(space, unit.card)?;
        if card.suspended {
            return Err(CardError::Suspended);
        }
        let prompt = card.content.prompt(unit.face).ok_or(CardError::CardNotFound)?;
        let at = self.now();
        let state = self.ports.repository.state(space, unit)?;
        let today = StudyDay::of(self.ports.clock, at);
        let early = state.as_ref().is_some_and(|state| match state.due {
            Due::At(due) => due > at,
            Due::Day(day) => day > today,
        });
        if early {
            return Err(CardError::NotDue);
        }
        let history = self.ports.repository.unit_history(space, unit)?;
        let model = self.model(space)?;
        let options = self.ports.repository.options(space)?.unwrap_or_default();
        // A state left by another model version is rebuilt from the history under the current one.
        let rebuilt = match &state {
            Some(state) if state.model != model.id => replay(self.ports.scheduler, &model, &history)?,
            other => other.clone(),
        };
        let previous = rebuilt.map(|state| state.previous_at(at));
        let forecast = self.ports.scheduler.forecast(&model, previous, options.retention)?;
        // A step never crosses the rollover, so a lapse comes back within the same study day.
        let left = next_rollover(self.ports.clock, at) - at - time::Duration::SECOND;
        let step = left.whole_seconds().clamp(0, i64::from(options.step.seconds())) as u32;
        Ok(Presentation {
            space,
            unit,
            prompt,
            at,
            seq: history.len() as u64 + 1,
            card_revision: card.revision,
            intervals: plan(&forecast, step),
            previous_interval: state.map(|state| state.interval),
            forecast,
            model,
        })
    }

    pub fn answer(&self, shown: &Presentation, rating: Rating, took: Duration) -> Result<LogEntry, CardError> {
        self.writable(shown.space)?;
        if self.now() - shown.at > PRESENTATION_LIMIT {
            return Err(CardError::PresentationExpired);
        }
        let day = StudyDay::of(self.ports.clock, shown.at);
        let interval = shown.intervals.get(rating);
        let entry = LogEntry {
            id: ReviewId::from(self.ports.ids.next_id()),
            space: shown.space,
            unit: shown.unit,
            seq: shown.seq,
            at: shown.at,
            study_day: day,
            entry: Entry::Answer(Answer {
                rating,
                response_time: Duration::from_millis(u64::try_from(took.as_millis()).unwrap_or(u64::MAX)),
                previous: shown.previous_interval,
                interval,
                recall: shown.forecast.recall,
                model: shown.model.id.clone(),
            }),
        };
        let memory = shown.forecast.answers.get(rating).memory;
        let state = CardState::after(memory, shown.model.id.clone(), shown.at, day, interval);
        self.ports.repository.record(Commit {
            entry: &entry,
            state: Some(&state),
            model: &shown.model,
            card_revision: Some(shown.card_revision),
        })?;
        Ok(entry)
    }

    pub fn state(&self, space: SpaceId, unit: UnitId) -> Result<Option<CardState>, CardError> {
        self.readable(space)?;
        Ok(self.ports.repository.state(space, unit)?)
    }

    pub fn history_of(&self, space: SpaceId, unit: UnitId) -> Result<Vec<LogEntry>, CardError> {
        self.readable(space)?;
        Ok(self.ports.repository.unit_history(space, unit)?)
    }

    pub fn undo(&self, scope: Scope) -> Result<LogEntry, CardError> {
        let spaces = self.in_scope(scope)?;
        let last = self.ports.repository.latest_answer(&spaces)?;
        let last = last.ok_or(CardError::NothingToUndo)?;
        let at = self.now();
        let today = StudyDay::of(self.ports.clock, at);
        if last.study_day != today && at - last.at > PRESENTATION_LIMIT {
            return Err(CardError::UndoTooOld);
        }
        let mut history = self.ports.repository.unit_history(last.space, last.unit)?;
        let entry = LogEntry {
            id: ReviewId::from(self.ports.ids.next_id()),
            space: last.space,
            unit: last.unit,
            seq: history.len() as u64 + 1,
            at,
            study_day: today,
            entry: Entry::Undo { answer: last.id },
        };
        history.push(entry.clone());
        let model = self.model(last.space)?;
        let state = replay(self.ports.scheduler, &model, &history)?;
        self.ports.repository.record(Commit {
            entry: &entry,
            state: state.as_ref(),
            model: &model,
            card_revision: None,
        })?;
        Ok(entry)
    }

    pub fn recalculate(&self, space: SpaceId, model: &MemoryModel) -> Result<usize, CardError> {
        self.writable(space)?;
        let mut changed = 0;
        for (unit, state) in self.ports.repository.states(space)? {
            if state.model == model.id {
                continue;
            }
            let history = self.ports.repository.unit_history(space, unit)?;
            if let Some(state) = replay(self.ports.scheduler, model, &history)? {
                let seq = history.len() as u64;
                match self.ports.repository.save_state(space, unit, seq, &state, model) {
                    Ok(()) => changed += 1,
                    // Answered meanwhile: that answer already left a newer state.
                    Err(CardRepositoryError::Conflict) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Ok(changed)
    }

    pub fn stats(&self, space: SpaceId, days: u32) -> Result<Stats, CardError> {
        let desired = self.options(space)?.retention;
        let history = self.ports.repository.history(space)?;
        let undone: HashSet<ReviewId> = history
            .iter()
            .filter_map(|entry| match entry.entry {
                Entry::Undo { answer } => Some(answer),
                Entry::Answer(_) => None,
            })
            .collect();
        let mut observed = Observed { recalled: 0, total: 0 };
        for entry in &history {
            match &entry.entry {
                Entry::Answer(answer)
                    if matches!(answer.previous, Some(Interval::Days(_))) && !undone.contains(&entry.id) =>
                {
                    observed.total += 1;
                    observed.recalled += u32::from(answer.rating != Rating::Again);
                }
                _ => {}
            }
        }
        let today = StudyDay::of(self.ports.clock, self.now());
        let mut load: Vec<(StudyDay, u32)> = (0..days).map(|ahead| (today.plus(ahead), 0)).collect();
        let states: HashMap<UnitId, CardState> = self.ports.repository.states(space)?.into_iter().collect();
        let cards = self.ports.repository.cards(space)?;
        for unit in cards.iter().filter(|card| !card.suspended).flat_map(Card::units) {
            let day = match states.get(&unit).map(|state| state.due) {
                Some(Due::Day(day)) => day.max(today),
                Some(Due::At(_)) => today,
                None => continue,
            };
            if let Some((_, count)) = load.iter_mut().find(|(known, _)| *known == day) {
                *count += 1;
            }
        }
        Ok(Stats {
            desired,
            observed: (observed.total > 0).then_some(observed),
            load,
        })
    }

    fn model(&self, space: SpaceId) -> Result<MemoryModel, CardError> {
        let Some(models) = self.models else {
            return Ok(self.ports.scheduler.default_model());
        };
        match resolve(models, self.ports.repository, self.ports.scheduler, space) {
            Ok(version) => Ok(version.model),
            Err(TuningError::Cards(error)) => Err(error),
            Err(other) => Err(CardError::Repository(CardRepositoryError::Storage(other.to_string()))),
        }
    }

    fn now(&self) -> OffsetDateTime {
        now(self.ports.clock)
    }

    fn in_scope(&self, scope: Scope) -> Result<Vec<SpaceId>, CardError> {
        match scope {
            Scope::Study(space) => {
                self.writable(space)?;
                Ok(vec![space])
            }
            Scope::AllStudies => Ok(self.ports.studies.active_studies()?),
        }
    }

    fn readable(&self, space: SpaceId) -> Result<StudyState, CardError> {
        match self.ports.studies.state(space)? {
            StudyState::NotStudy => Err(CardError::NotAStudy),
            state => Ok(state),
        }
    }

    fn writable(&self, space: SpaceId) -> Result<(), CardError> {
        match self.readable(space)? {
            StudyState::ArchivedStudy => Err(CardError::SpaceArchived),
            _ => Ok(()),
        }
    }

    fn held(&self, space: SpaceId, id: CardId) -> Result<Card, CardError> {
        let card = self.ports.repository.find(space, id)?;
        card.filter(|card| card.deleted_at.is_none())
            .ok_or(CardError::CardNotFound)
    }

    fn change(
        &self,
        space: SpaceId,
        id: CardId,
        revision: u64,
        apply: impl FnOnce(&mut Card),
    ) -> Result<Card, CardError> {
        self.writable(space)?;
        let mut card = self.held(space, id)?;
        apply(&mut card);
        card.updated_at = self.now();
        card.revision = revision.saturating_add(1);
        self.ports.repository.update(&card, revision)?;
        Ok(card)
    }
}
