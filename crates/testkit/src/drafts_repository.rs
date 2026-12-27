use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cards::{
    Card, CardDraft, CardRepository, DraftInbox, DraftRepository, DraftRepositoryError, DraftState, Origins,
    OriginsError, Shelf, Ticket,
};
use kernel::{DraftId, Sha256, SourceRef, SpaceId, SyncRunId};
use sync::{
    Claim, ExcerptRef, Failure, JobState, MAX_ATTEMPTS, NewItem, QueueError, Release, Run, SyncRepository, Task,
};
use time::OffsetDateTime;

use crate::InMemoryCards;

type Outcome<T> = Result<T, DraftRepositoryError>;
type Queued<T> = Result<T, QueueError>;

#[derive(Debug, Default, Clone)]
struct State {
    drafts: BTreeMap<DraftId, CardDraft>,
    runs: Vec<(SyncRunId, SpaceId, OffsetDateTime, Vec<Task>)>,
}

impl State {
    fn tasks(&self) -> impl Iterator<Item = (SpaceId, &Task)> {
        self.runs
            .iter()
            .flat_map(|(_, space, _, tasks)| tasks.iter().map(|task| (*space, task)))
    }

    fn run_mut(&mut self, space: SpaceId, run: SyncRunId) -> Queued<&mut Vec<Task>> {
        self.runs
            .iter_mut()
            .find(|(id, owner, _, _)| *id == run && *owner == space)
            .map(|(_, _, _, tasks)| tasks)
            .ok_or(QueueError::NotFound)
    }

    fn visible(&self, draft: &CardDraft) -> bool {
        draft.record().ticket.is_none_or(|ticket| {
            self.tasks()
                .any(|(_, task)| task.item == ticket.item && task.state == JobState::Done)
        })
    }

    fn current(&self, ticket: Ticket, space: SpaceId) -> bool {
        self.runs.iter().any(|(run, owner, _, tasks)| {
            *run == ticket.run
                && *owner == space
                && tasks.iter().any(|task| {
                    task.item == ticket.item && task.state == JobState::Running && task.attempts == ticket.attempt
                })
        })
    }

    fn discard_staged(&mut self, task: &Task) {
        self.drafts.retain(|_, draft| {
            let staged = draft.state() == DraftState::Proposed;
            !(staged && draft.record().ticket.is_some_and(|ticket| ticket.item == task.item))
        });
    }

    fn stop(&mut self, matches: impl Fn(SyncRunId, SpaceId, &Task) -> bool, change: impl Fn(&mut Task)) -> usize {
        let mut stopped = Vec::new();
        for (run, space, _, tasks) in &mut self.runs {
            for task in tasks.iter_mut().filter(|task| matches(*run, *space, task)) {
                change(task);
                stopped.push(task.clone());
            }
        }
        for task in &stopped {
            self.discard_staged(task);
        }
        stopped.len()
    }

    fn owned(&mut self, claim: &Claim) -> Queued<&mut Task> {
        self.run_mut(claim.space, claim.run)
            .ok()
            .and_then(|tasks| {
                tasks.iter_mut().find(|task| {
                    task.job == claim.job && task.state == JobState::Running && task.attempts == claim.attempt
                })
            })
            .ok_or(QueueError::Lost)
    }
}

fn park(task: &mut Task, state: JobState, failure: Option<Failure>) {
    task.state = state;
    task.failure = failure;
    task.lease_until = None;
}

fn abandoned(task: &mut Task) {
    let failure = (task.attempts >= MAX_ATTEMPTS).then_some(Failure::Interrupted);
    park(task, JobState::Pending, failure);
}

#[derive(Debug, Default, Clone)]
pub struct InMemoryDrafts {
    cards: InMemoryCards,
    state: Arc<Mutex<State>>,
}

impl InMemoryDrafts {
    pub fn new(cards: InMemoryCards) -> Self {
        Self {
            cards,
            state: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn shelf_of(&self, state: &State, space: SpaceId) -> Outcome<Shelf> {
        let cards = self.cards.cards(space);
        let drafts = state.drafts.values().filter(|draft| draft.space() == space);
        Ok(Shelf {
            cards: cards.map_err(|error| DraftRepositoryError::Storage(error.to_string()))?,
            drafts: drafts.cloned().collect(),
        })
    }

    fn replace(state: &mut State, draft: &CardDraft, expected: u64) -> Outcome<()> {
        let stored = state
            .drafts
            .get_mut(&draft.id())
            .filter(|stored| stored.space() == draft.space())
            .ok_or(DraftRepositoryError::NotFound)?;
        if stored.revision() != expected || !stored.state().is_pending() {
            return Err(DraftRepositoryError::Conflict);
        }
        *stored = draft.clone();
        Ok(())
    }

    fn insert(state: &mut State, space: SpaceId, new: Vec<CardDraft>) -> Outcome<()> {
        for draft in new {
            if draft.space() != space || draft.state() != DraftState::Proposed {
                return Err(DraftRepositoryError::Conflict);
            }
            if draft
                .record()
                .ticket
                .is_some_and(|ticket| !state.current(ticket, space))
            {
                return Err(DraftRepositoryError::StaleTicket);
            }
            if state.drafts.insert(draft.id(), draft).is_some() {
                return Err(DraftRepositoryError::DuplicateId);
            }
        }
        Ok(())
    }
}

impl DraftInbox for InMemoryDrafts {
    fn shelf(&self, space: SpaceId) -> Outcome<Shelf> {
        self.shelf_of(&self.lock(), space)
    }

    fn add(&self, space: SpaceId, decide: &mut dyn FnMut(&Shelf) -> Vec<CardDraft>) -> Outcome<()> {
        let mut state = self.lock();
        let new = decide(&self.shelf_of(&state, space)?);
        let mut updated = state.clone();
        Self::insert(&mut updated, space, new)?;
        *state = updated;
        Ok(())
    }
}

impl DraftRepository for InMemoryDrafts {
    fn find(&self, space: SpaceId, id: DraftId) -> Outcome<Option<CardDraft>> {
        let state = self.lock();
        let found = state.drafts.get(&id);
        Ok(found
            .filter(|draft| draft.space() == space && state.visible(draft))
            .cloned())
    }

    fn drafts(&self, space: SpaceId) -> Outcome<Vec<CardDraft>> {
        let state = self.lock();
        let owned = state.drafts.values();
        let mut found: Vec<CardDraft> = owned
            .filter(|draft| draft.space() == space && state.visible(draft))
            .cloned()
            .collect();
        found.sort_by_key(|draft| (draft.record().created_at, draft.id()));
        Ok(found)
    }

    fn save(&self, draft: &CardDraft, expected: u64) -> Outcome<()> {
        Self::replace(&mut self.lock(), draft, expected)
    }

    fn approve(&self, draft: &CardDraft, expected: u64, card: &Card) -> Outcome<()> {
        let mut state = self.lock();
        let mut updated = state.clone();
        Self::replace(&mut updated, draft, expected)?;
        self.cards
            .insert(card)
            .map_err(|error| DraftRepositoryError::Storage(error.to_string()))?;
        *state = updated;
        Ok(())
    }
}

impl SyncRepository for InMemoryDrafts {
    fn enqueue(&self, space: SpaceId, run: SyncRunId, items: &[NewItem], at: OffsetDateTime) -> Queued<usize> {
        let mut state = self.lock();
        let mut queued: Vec<Task> = Vec::new();
        for new in items {
            let same = |task: &Task| task.excerpt == new.excerpt;
            let busy = state.tasks().any(|(owner, task)| {
                owner == space && same(task) && matches!(task.state, JobState::Done | JobState::Running)
            });
            if busy || queued.iter().any(same) {
                continue;
            }
            state.stop(
                |_, owner, task| owner == space && same(task) && task.state == JobState::Pending,
                |task| park(task, JobState::Cancelled, None),
            );
            queued.push(Task {
                job: new.job,
                item: new.item,
                excerpt: new.excerpt.clone(),
                state: JobState::Pending,
                failure: None,
                attempts: 0,
                lease_until: None,
            });
        }
        let count = queued.len();
        if count > 0 {
            if state.runs.iter().any(|(id, ..)| *id == run) {
                return Err(QueueError::DuplicateId);
            }
            state.runs.push((run, space, at, queued));
        }
        Ok(count)
    }

    fn processed(&self, space: SpaceId, excerpt: &ExcerptRef) -> Queued<bool> {
        Ok(self
            .lock()
            .tasks()
            .any(|(owner, task)| owner == space && task.excerpt == *excerpt && task.state == JobState::Done))
    }

    fn done(&self, space: SpaceId) -> Queued<Vec<ExcerptRef>> {
        Ok(self
            .lock()
            .tasks()
            .filter(|(owner, task)| *owner == space && task.state == JobState::Done)
            .map(|(_, task)| task.excerpt.clone())
            .collect())
    }

    fn claim(&self, space: SpaceId, run: SyncRunId, now: OffsetDateTime, lease: Duration) -> Queued<Option<Claim>> {
        let mut state = self.lock();
        let expired =
            |task: &Task| task.state == JobState::Running && task.lease_until.is_some_and(|until| until <= now);
        state.stop(
            |id, owner, task| id == run && owner == space && expired(task) && task.attempts >= MAX_ATTEMPTS,
            abandoned,
        );
        let Ok(tasks) = state.run_mut(space, run) else {
            return Ok(None);
        };
        let free = |task: &&mut Task| (task.state == JobState::Pending && task.failure.is_none()) || expired(task);
        let Some(task) = tasks.iter_mut().find(free) else {
            return Ok(None);
        };
        task.state = JobState::Running;
        task.attempts += 1;
        task.lease_until = Some(now + lease);
        let claimed = task.clone();
        state.discard_staged(&claimed);
        Ok(Some(Claim {
            job: claimed.job,
            space,
            run,
            item: claimed.item,
            excerpt: claimed.excerpt,
            attempt: claimed.attempts,
        }))
    }

    fn complete(
        &self,
        claim: &Claim,
        _at: OffsetDateTime,
        decide: &mut dyn FnMut(&Shelf) -> Vec<CardDraft>,
    ) -> Queued<()> {
        let mut state = self.lock();
        let mut updated = state.clone();
        updated.owned(claim)?;
        let storage = |error: DraftRepositoryError| QueueError::Storage(error.to_string());
        let new = decide(&self.shelf_of(&updated, claim.space).map_err(storage)?);
        if new.iter().any(|draft| draft.record().ticket != Some(claim.ticket())) {
            return Err(QueueError::Lost);
        }
        Self::insert(&mut updated, claim.space, new).map_err(storage)?;
        park(updated.owned(claim)?, JobState::Done, None);
        *state = updated;
        Ok(())
    }

    fn release(&self, claim: &Claim, release: Release, _at: OffsetDateTime) -> Queued<()> {
        let mut state = self.lock();
        let task = state.owned(claim)?;
        match release {
            Release::Retry => park(task, JobState::Pending, None),
            Release::Hold(failure) => park(task, JobState::Pending, Some(failure)),
            Release::Drop(failure) => park(task, JobState::Cancelled, Some(failure)),
        }
        let released = task.clone();
        state.discard_staged(&released);
        Ok(())
    }

    fn hold(&self, space: SpaceId, run: SyncRunId, failure: Failure, _at: OffsetDateTime) -> Queued<()> {
        let mut state = self.lock();
        state.run_mut(space, run)?;
        state.stop(
            |id, _, task| id == run && task.state == JobState::Pending && task.failure.is_none(),
            |task| task.failure = Some(failure),
        );
        Ok(())
    }

    fn cancel(&self, space: SpaceId, run: SyncRunId, _at: OffsetDateTime) -> Queued<()> {
        let mut state = self.lock();
        state.run_mut(space, run)?;
        state.stop(
            |id, _, task| id == run && matches!(task.state, JobState::Pending | JobState::Running),
            |task| park(task, JobState::Cancelled, None),
        );
        Ok(())
    }

    fn resume(&self, space: SpaceId, run: SyncRunId, _at: OffsetDateTime) -> Queued<()> {
        let mut state = self.lock();
        let tasks = state.run_mut(space, run)?;
        for task in tasks.iter_mut().filter(|task| task.state == JobState::Pending) {
            task.failure = None;
        }
        Ok(())
    }

    fn recover(&self, _at: OffsetDateTime) -> Queued<usize> {
        Ok(self
            .lock()
            .stop(|_, _, task| task.state == JobState::Running, abandoned))
    }

    fn run(&self, space: SpaceId, run: SyncRunId) -> Queued<Run> {
        let state = self.lock();
        let found = state.runs.iter().find(|(id, owner, ..)| *id == run && *owner == space);
        let (_, _, at, tasks) = found.ok_or(QueueError::NotFound)?;
        Ok(Run {
            id: run,
            space,
            created_at: *at,
            tasks: tasks.clone(),
        })
    }

    fn runs(&self, space: SpaceId) -> Queued<Vec<SyncRunId>> {
        let state = self.lock();
        let owned = state.runs.iter().filter(|(_, owner, ..)| *owner == space);
        Ok(owned.map(|(id, ..)| *id).collect())
    }
}

#[derive(Debug, Default)]
pub struct InMemoryOrigins {
    held: Mutex<Vec<(SpaceId, SourceRef)>>,
}

impl InMemoryOrigins {
    pub fn add(&self, space: SpaceId, source: SourceRef) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((space, source));
    }
}

impl Origins for InMemoryOrigins {
    fn holds(&self, space: SpaceId, source: &SourceRef) -> Result<bool, OriginsError> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(held.iter().any(|(owner, known)| *owner == space && known == source))
    }
}

impl InMemoryDrafts {
    pub fn start_task(&self, space: SpaceId, source: SourceRef, hash: Sha256) -> Ticket {
        use kernel::IdGenerator;

        static IDS: std::sync::LazyLock<crate::SequentialIds> = std::sync::LazyLock::new(crate::SequentialIds::default);
        let run = SyncRunId::from(IDS.next_id());
        let item = NewItem {
            item: IDS.next_id().into(),
            job: IDS.next_id().into(),
            excerpt: ExcerptRef { source, hash },
        };
        let at = OffsetDateTime::UNIX_EPOCH;
        let started = self
            .enqueue(space, run, &[item], at)
            .and_then(|_| self.claim(space, run, at, Duration::from_secs(3600)));
        match started {
            Ok(Some(claim)) => claim.ticket(),
            other => panic!("task not started: {other:?}"),
        }
    }

    pub fn finish_task(&self, space: SpaceId, ticket: Ticket) {
        let mut state = self.lock();
        let Ok(tasks) = state.run_mut(space, ticket.run) else {
            panic!("unknown run");
        };
        for task in tasks.iter_mut().filter(|task| task.item == ticket.item) {
            park(task, JobState::Done, None);
        }
    }
}
