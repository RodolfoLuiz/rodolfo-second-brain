use std::time::Duration;

use cards::{
    CardContent, CardError, DraftInbox, Generation, Meaning, Origins, Proposal, ProposalPorts, Proposals, Studies,
    StudyState, Submission,
};
use kernel::{Clock, IdGenerator, JobId, SettingError, SpaceId, SyncItemId, SyncRunId};

use crate::{
    CancelToken, CardOutput, CardTask, Claim, ConfigError, Excerpt, ExcerptRef, Failure, LlmConfig,
    MAX_GENERATED_CARDS, NewItem, ProviderError, ProviderId, Providers, QueueError, Release, SyncRepository,
    TaskConfig, TaskKind, UntrustedText,
};

pub const LEASE_MARGIN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha ao ler o trecho: {0}")]
pub struct ExcerptError(pub String);

pub trait ExcerptSource: Send + Sync {
    fn text(&self, space: SpaceId, excerpt: &ExcerptRef) -> Result<Option<UntrustedText>, ExcerptError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    #[error("{0}")]
    Cards(#[from] CardError),
    #[error("{0}")]
    Queue(#[from] QueueError),
    #[error("{0}")]
    Config(#[from] ConfigError),
    #[error("confirme o envio do conteúdo ao provedor antes de gerar cards")]
    ConsentNeeded(ProviderId),
    #[error("a prévia é de outro estudo")]
    OtherSpace,
    #[error("falha ao ler o material do estudo: {0}")]
    Library(String),
    #[error("falha ao gravar no brain: {0}")]
    Brain(String),
    #[error("{0}")]
    Settings(#[from] SettingError),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Idle,
    Completed(Submission),
    Held(Failure),
    Stopped(Failure),
    Dropped(Failure),
    Interrupted,
    Lost,
}

#[derive(Clone, Copy)]
pub struct WorkerPorts<'a> {
    pub queue: &'a dyn SyncRepository,
    pub inbox: &'a dyn DraftInbox,
    pub studies: &'a dyn Studies,
    pub origins: &'a dyn Origins,
    pub excerpts: &'a dyn ExcerptSource,
    pub providers: &'a Providers,
    pub config: LlmConfig<'a>,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
    pub meaning: Option<&'a dyn Meaning>,
}

#[derive(Clone, Copy)]
pub struct Worker<'a> {
    ports: WorkerPorts<'a>,
}

impl<'a> Worker<'a> {
    pub fn new(ports: WorkerPorts<'a>) -> Self {
        Self { ports }
    }

    pub fn enqueue(&self, space: SpaceId, excerpts: &[ExcerptRef]) -> Result<Option<SyncRunId>, SyncError> {
        self.active(space)?;
        let run = SyncRunId::from(self.ports.ids.next_id());
        let items: Vec<NewItem> = excerpts
            .iter()
            .map(|excerpt| NewItem {
                item: SyncItemId::from(self.ports.ids.next_id()),
                job: JobId::from(self.ports.ids.next_id()),
                excerpt: excerpt.clone(),
            })
            .collect();
        let queued = self
            .ports
            .queue
            .enqueue(space, run, &items, self.ports.clock.now_utc())?;
        Ok((queued > 0).then_some(run))
    }

    pub fn run_next(&self, space: SpaceId, run: SyncRunId, cancel: &CancelToken) -> Result<Step, SyncError> {
        if cancel.is_cancelled() {
            return Ok(Step::Interrupted);
        }
        self.active(space)?;
        let config = self.ports.config.get(TaskKind::CardGeneration)?;
        if self.ports.providers.cards(&config.provider).is_err() {
            self.ports
                .queue
                .hold(space, run, Failure::UnknownProvider, self.ports.clock.now_utc())?;
            return Ok(Step::Stopped(Failure::UnknownProvider));
        }
        let lease = config.timeout + LEASE_MARGIN;
        let Some(claim) = self.ports.queue.claim(space, run, self.ports.clock.now_utc(), lease)? else {
            return Ok(Step::Idle);
        };
        match self.generate(&claim, config, cancel) {
            Ok(step) => Ok(step),
            Err(error) => {
                let held = Release::Hold(Failure::Failed);
                match self.ports.queue.release(&claim, held, self.ports.clock.now_utc()) {
                    Ok(()) | Err(QueueError::Lost) => Err(error),
                    Err(other) => Err(other.into()),
                }
            }
        }
    }

    fn generate(&self, claim: &Claim, config: TaskConfig, cancel: &CancelToken) -> Result<Step, SyncError> {
        let text = match self.ports.excerpts.text(claim.space, &claim.excerpt) {
            Ok(Some(text)) => text,
            Ok(None) => {
                return self.release(
                    claim,
                    Release::Drop(Failure::SourceGone),
                    Step::Dropped(Failure::SourceGone),
                );
            }
            Err(_) => return self.release(claim, Release::Hold(Failure::Failed), Step::Held(Failure::Failed)),
        };
        let Ok(provider) = self.ports.providers.cards(&config.provider) else {
            let failure = Failure::UnknownProvider;
            return self.release(claim, Release::Hold(failure), Step::Stopped(failure));
        };
        let proposals = self.proposals();
        let task = CardTask {
            space: claim.space,
            run: claim.run,
            item: claim.item,
            attempt: claim.attempt,
            excerpt: Excerpt {
                source: claim.excerpt.source.clone(),
                hash: claim.excerpt.hash,
                text,
            },
            guidelines: proposals.guidelines(claim.space)?,
            config,
        };
        let cards = match provider.generate(&task, cancel) {
            Ok(CardOutput::Cards(cards)) if cards.len() > MAX_GENERATED_CARDS => Err(ProviderError::TooLarge),
            Ok(CardOutput::Cards(cards)) => Ok(cards),
            Ok(CardOutput::Delegated) => Ok(Vec::new()),
            Err(error) => Err(error),
        };
        match cards {
            Ok(cards) => self.complete(claim, &proposals, cards),
            Err(error) => self.failed(claim, error),
        }
    }

    fn complete(&self, claim: &Claim, proposals: &Proposals<'_>, cards: Vec<CardContent>) -> Result<Step, SyncError> {
        let generation = Generation::Excerpt {
            ticket: claim.ticket(),
            source: claim.excerpt.source.clone(),
            hash: claim.excerpt.hash,
        };
        let cards = cards.into_iter().map(|content| Proposal { content, source: None });
        let mut screening = proposals.screening(claim.space, generation, cards.collect())?;
        let now = self.ports.clock.now_utc();
        match self
            .ports
            .queue
            .complete(claim, now, &mut |shelf| screening.judge(shelf))
        {
            Ok(()) => Ok(Step::Completed(screening.into_submission())),
            Err(QueueError::Lost) => Ok(Step::Lost),
            Err(error) => Err(error.into()),
        }
    }

    fn failed(&self, claim: &Claim, error: ProviderError) -> Result<Step, SyncError> {
        let (failure, stops) = match error {
            ProviderError::Cancelled => return self.release(claim, Release::Retry, Step::Interrupted),
            ProviderError::QuotaExhausted => (Failure::Quota, true),
            ProviderError::Unavailable => (Failure::Unavailable, true),
            ProviderError::NotAuthenticated => (Failure::NotAuthenticated, true),
            ProviderError::TimedOut => (Failure::TimedOut, false),
            ProviderError::InvalidResponse => (Failure::InvalidResponse, false),
            ProviderError::TooLarge => (Failure::TooLarge, false),
            ProviderError::OffSchema => (Failure::OffSchema, false),
            ProviderError::Failed => (Failure::Failed, false),
        };
        let step = if stops {
            Step::Stopped(failure)
        } else {
            Step::Held(failure)
        };
        let step = self.release(claim, Release::Hold(failure), step)?;
        if stops && step != Step::Lost {
            let now = self.ports.clock.now_utc();
            self.ports.queue.hold(claim.space, claim.run, failure, now)?;
        }
        Ok(step)
    }

    fn release(&self, claim: &Claim, release: Release, step: Step) -> Result<Step, SyncError> {
        match self.ports.queue.release(claim, release, self.ports.clock.now_utc()) {
            Ok(()) => Ok(step),
            Err(QueueError::Lost) => Ok(Step::Lost),
            Err(error) => Err(error.into()),
        }
    }

    fn proposals(&self) -> Proposals<'a> {
        Proposals::new(ProposalPorts {
            inbox: self.ports.inbox,
            studies: self.ports.studies,
            origins: self.ports.origins,
            clock: self.ports.clock,
            ids: self.ports.ids,
            meaning: self.ports.meaning,
        })
    }

    fn active(&self, space: SpaceId) -> Result<(), CardError> {
        match self.ports.studies.state(space)? {
            StudyState::ActiveStudy => Ok(()),
            StudyState::ArchivedStudy => Err(CardError::SpaceArchived),
            StudyState::NotStudy => Err(CardError::NotAStudy),
        }
    }
}
