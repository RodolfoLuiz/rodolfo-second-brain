use std::collections::{HashMap, HashSet};

use cards::{CardError, DraftInbox, Meaning, Origins, Studies, StudyState};
use kernel::{Clock, IdGenerator, SettingStore, Sha256, SourceRef, SpaceId, SyncRunId};

use crate::library::Library;
use crate::{
    CancelToken, ExcerptError, ExcerptRef, Failure, JobState, LlmConfig, ProviderId, Providers, Step, SyncError,
    SyncKind, SyncRepository, TaskKind, Worker, WorkerPorts,
};

const CONSENTED: &str = "granted";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    New,
    Changed,
    Unchanged,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub source: SourceRef,
    pub kind: Option<SyncKind>,
    pub title: String,
    pub change: Change,
    pub excerpts: Vec<ExcerptRef>,
    pub oversize: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub space: SpaceId,
    pub provider: ProviderId,
    pub items: Vec<Item>,
}

impl Preview {
    pub fn excerpts(&self, excluded: &[SourceRef]) -> Vec<ExcerptRef> {
        let mut seen = HashSet::new();
        self.items
            .iter()
            .filter(|item| !excluded.contains(&item.source))
            .flat_map(|item| item.excerpts.iter())
            .filter(|excerpt| seen.insert((*excerpt).clone()))
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Progress {
    pub pending: usize,
    pub running: usize,
    pub done: usize,
    pub cancelled: usize,
    pub failures: Vec<(SourceRef, Failure)>,
    pub waiting_approval: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BrainError(pub String);

// Where the brain (phase 6) plugs in. Both calls must be safe to repeat.
pub trait Brain: Send + Sync {
    fn record(&self, space: SpaceId, sources: &[SourceRef]) -> Result<(), BrainError>;
    fn retire(&self, space: SpaceId, sources: &[SourceRef]) -> Result<(), BrainError>;
    // What the brain keeps of one space, synced or not according to the queue.
    fn held(&self, space: SpaceId) -> Result<Vec<SourceRef>, BrainError>;
}

pub struct NoBrain;

impl Brain for NoBrain {
    fn record(&self, _: SpaceId, _: &[SourceRef]) -> Result<(), BrainError> {
        Ok(())
    }

    fn retire(&self, _: SpaceId, _: &[SourceRef]) -> Result<(), BrainError> {
        Ok(())
    }

    fn held(&self, _: SpaceId) -> Result<Vec<SourceRef>, BrainError> {
        Ok(Vec::new())
    }
}

#[derive(Clone, Copy)]
pub struct SyncPorts<'a> {
    pub queue: &'a dyn SyncRepository,
    pub inbox: &'a dyn DraftInbox,
    pub studies: &'a dyn Studies,
    pub origins: &'a dyn Origins,
    pub library: Library<'a>,
    pub brain: &'a dyn Brain,
    pub providers: &'a Providers,
    pub config: LlmConfig<'a>,
    pub settings: &'a dyn SettingStore,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
    pub meaning: Option<&'a dyn Meaning>,
}

#[derive(Clone, Copy)]
pub struct Synchronizer<'a> {
    ports: SyncPorts<'a>,
}

impl<'a> Synchronizer<'a> {
    pub fn new(ports: SyncPorts<'a>) -> Self {
        Self { ports }
    }

    pub fn preview(&self, space: SpaceId) -> Result<Preview, SyncError> {
        self.active(space)?;
        let provider = self.ports.config.get(TaskKind::CardGeneration)?.provider;
        let mut done: HashMap<SourceRef, HashSet<Sha256>> = HashMap::new();
        for excerpt in self.ports.queue.done(space)? {
            done.entry(excerpt.source).or_default().insert(excerpt.hash);
        }
        let mut items = Vec::new();
        for material in self.ports.library.materials(space).map_err(unreadable)? {
            let known = done.remove(&material.source);
            let empty = HashSet::new();
            let split = material.split(known.as_ref().unwrap_or(&empty));
            if known.is_none() && split.chunks.is_empty() && split.oversize == 0 {
                continue;
            }
            let excerpts: Vec<ExcerptRef> = split
                .chunks
                .iter()
                .filter(|chunk| !known.as_ref().is_some_and(|known| known.contains(&chunk.hash)))
                .map(|chunk| ExcerptRef {
                    source: material.source.clone(),
                    hash: chunk.hash,
                })
                .collect();
            let change = match &known {
                None => Change::New,
                Some(_) if excerpts.is_empty() => Change::Unchanged,
                Some(_) => Change::Changed,
            };
            items.push(Item {
                source: material.source,
                kind: Some(material.kind),
                title: material.title,
                change,
                excerpts,
                oversize: split.oversize,
            });
        }
        let mut removed: Vec<SourceRef> = done.into_keys().collect();
        // Also what the brain holds although no excerpt of it was ever finished.
        for source in self.ports.brain.held(space).map_err(unwritable)? {
            if !items.iter().any(|item| item.source == source) && !removed.contains(&source) {
                removed.push(source);
            }
        }
        removed.sort_by_key(ToString::to_string);
        items.extend(removed.into_iter().map(|source| Item {
            source,
            kind: None,
            title: String::new(),
            change: Change::Removed,
            excerpts: Vec::new(),
            oversize: 0,
        }));
        Ok(Preview { space, provider, items })
    }

    // Writes what a finished Sync already covered and the brain lacks. Removals wait for the next Sync.
    pub fn catch_up(&self, space: SpaceId) -> Result<(), SyncError> {
        let preview = self.preview(space)?;
        let held = self.ports.brain.held(space).map_err(unwritable)?;
        let lacking: Vec<SourceRef> = preview
            .items
            .into_iter()
            .filter(|item| item.change == Change::Unchanged && !held.contains(&item.source))
            .map(|item| item.source)
            .collect();
        if !lacking.is_empty() {
            self.ports.brain.record(space, &lacking).map_err(unwritable)?;
        }
        Ok(())
    }

    pub fn confirm(&self, provider: &ProviderId) -> Result<(), SyncError> {
        Ok(self.ports.settings.set(&consent_key(provider), CONSENTED)?)
    }

    // The half of the Sync that does not depend on a provider.
    pub fn write(&self, space: SpaceId, preview: &Preview, excluded: &[SourceRef]) -> Result<(), SyncError> {
        if preview.space != space {
            return Err(SyncError::OtherSpace);
        }
        self.active(space)?;
        let chosen = |wanted: &[Change]| -> Vec<SourceRef> {
            let items = preview.items.iter().filter(|item| wanted.contains(&item.change));
            let sources = items.map(|item| item.source.clone());
            sources.filter(|source| !excluded.contains(source)).collect()
        };
        // The brain does not depend on the provider, so it is written first.
        // Unchanged ones too: a note back from the trash has nothing new, and its content has to return.
        let written = chosen(&[Change::New, Change::Changed, Change::Unchanged]);
        if !written.is_empty() {
            self.ports.brain.record(space, &written).map_err(unwritable)?;
        }
        let gone = chosen(&[Change::Removed]);
        if !gone.is_empty() {
            self.ports.brain.retire(space, &gone).map_err(unwritable)?;
        }
        Ok(())
    }

    pub fn execute(
        &self,
        space: SpaceId,
        preview: &Preview,
        excluded: &[SourceRef],
    ) -> Result<Option<SyncRunId>, SyncError> {
        self.write(space, preview, excluded)?;
        let excerpts = preview.excerpts(excluded);
        if excerpts.is_empty() {
            return Ok(None);
        }
        self.consented()?;
        self.worker().enqueue(space, &excerpts)
    }

    pub fn drive(
        &self,
        space: SpaceId,
        run: SyncRunId,
        cancel: &CancelToken,
        observe: &mut dyn FnMut(&Step),
    ) -> Result<Progress, SyncError> {
        self.consented()?;
        while !cancel.is_cancelled() {
            let step = self.worker().run_next(space, run, cancel)?;
            observe(&step);
            if matches!(step, Step::Idle | Step::Stopped(_) | Step::Interrupted) {
                break;
            }
        }
        self.progress(space, run)
    }

    pub fn progress(&self, space: SpaceId, run: SyncRunId) -> Result<Progress, SyncError> {
        let mut progress = Progress::default();
        for task in self.ports.queue.run(space, run)?.tasks {
            match task.state {
                JobState::Pending => progress.pending += 1,
                JobState::Running => progress.running += 1,
                JobState::Done => progress.done += 1,
                JobState::Cancelled => progress.cancelled += 1,
            }
            if let Some(failure) = task.failure {
                progress.failures.push((task.excerpt.source, failure));
            }
        }
        let drafts = self.ports.inbox.shelf(space).map_err(CardError::Drafts)?.drafts;
        progress.waiting_approval = drafts
            .iter()
            .filter(|draft| draft.state().is_pending())
            .filter(|draft| draft.record().ticket.is_some_and(|ticket| ticket.run == run))
            .count();
        Ok(progress)
    }

    pub fn cancel(&self, space: SpaceId, run: SyncRunId) -> Result<(), SyncError> {
        Ok(self.ports.queue.cancel(space, run, self.ports.clock.now_utc())?)
    }

    pub fn resume(&self, space: SpaceId, run: SyncRunId) -> Result<(), SyncError> {
        Ok(self.ports.queue.resume(space, run, self.ports.clock.now_utc())?)
    }

    // Only for the single app instance, before it starts any run.
    pub fn recover(&self) -> Result<usize, SyncError> {
        Ok(self.ports.queue.recover(self.ports.clock.now_utc())?)
    }

    fn consented(&self) -> Result<(), SyncError> {
        let provider = self.ports.config.get(TaskKind::CardGeneration)?.provider;
        match self.ports.settings.get(&consent_key(&provider))?.as_deref() {
            Some(CONSENTED) => Ok(()),
            _ => Err(SyncError::ConsentNeeded(provider)),
        }
    }

    fn active(&self, space: SpaceId) -> Result<(), SyncError> {
        match self.ports.studies.state(space).map_err(CardError::Studies)? {
            StudyState::ActiveStudy => Ok(()),
            StudyState::ArchivedStudy => Err(CardError::SpaceArchived.into()),
            StudyState::NotStudy => Err(CardError::NotAStudy.into()),
        }
    }

    fn worker(&self) -> Worker<'_> {
        Worker::new(WorkerPorts {
            queue: self.ports.queue,
            inbox: self.ports.inbox,
            studies: self.ports.studies,
            origins: self.ports.origins,
            excerpts: &self.ports.library,
            providers: self.ports.providers,
            config: self.ports.config,
            clock: self.ports.clock,
            ids: self.ports.ids,
            meaning: self.ports.meaning,
        })
    }
}

fn consent_key(provider: &ProviderId) -> String {
    format!("llm.consent.{}", provider.0)
}

fn unreadable(error: ExcerptError) -> SyncError {
    SyncError::Library(error.0)
}

fn unwritable(error: BrainError) -> SyncError {
    SyncError::Brain(error.0)
}
