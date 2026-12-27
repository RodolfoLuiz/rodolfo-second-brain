use std::collections::{BTreeMap, BTreeSet};

use kernel::{Clock, IdGenerator, ReviewId, SpaceId};
use time::{Duration, OffsetDateTime};

use crate::service::now;
use crate::{
    CardError, CardRepository, Cards, Comparison, Entry, LogEntry, MemoryModel, ModelId, ModelRepository,
    ModelRepositoryError, ModelTrainer, PastReview, Ports, ReviewSequence, Scheduler, Studies, StudyState,
    TrainerError, Trial, UnitId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Default,
    General,
    Study,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelVersion {
    pub level: Level,
    pub model: MemoryModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Evaluation,
    Restored,
    // Turning the adjustment off keeps the model of that moment.
    Pinned,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Activation {
    pub space: SpaceId,
    pub at: OffsetDateTime,
    pub cause: Cause,
    pub version: ModelVersion,
    pub previous: ModelVersion,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    pub space: SpaceId,
    pub at: OffsetDateTime,
    pub cut: OffsetDateTime,
    pub training: u32,
    pub general_training: u32,
    pub validation: u32,
    pub active: MemoryModel,
    pub comparison: Comparison,
    pub activated: Option<ModelId>,
}

// A review counts when the unit had an earlier one, which is what a model can predict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TuningPolicy {
    pub min_training: u32,
    pub min_validation: u32,
    pub interval: Duration,
    // How long a training that failed waits before the next one.
    pub retry: Duration,
}

impl Default for TuningPolicy {
    fn default() -> Self {
        Self {
            min_training: 400,
            min_validation: 100,
            interval: Duration::days(30),
            retry: Duration::DAY,
        }
    }
}

impl TuningPolicy {
    fn validation_of(reviews: u32) -> u32 {
        reviews / 5
    }

    fn enough(&self, reviews: u32) -> bool {
        let validation = Self::validation_of(reviews);
        validation >= self.min_validation && reviews - validation >= self.min_training
    }

    pub fn missing(&self, reviews: u32) -> u32 {
        let floor = self
            .min_validation
            .saturating_mul(5)
            .max(self.min_training.saturating_add(self.min_validation));
        let mut needed = reviews.max(floor);
        while !self.enough(needed) && needed < u32::MAX {
            needed += 1;
        }
        needed - reviews
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Disabled,
    NotDue { next: OffsetDateTime },
    NotEnough { missing: u32 },
    Kept(Evaluation),
    Activated(Evaluation),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TuningError {
    #[error("esse modelo não está no histórico deste estudo")]
    ModelNotFound,
    #[error("{0}")]
    Cards(#[from] CardError),
    #[error("{0}")]
    Models(#[from] ModelRepositoryError),
    #[error("{0}")]
    Trainer(#[from] TrainerError),
}

#[derive(Clone, Copy)]
pub struct TuningPorts<'a> {
    pub cards: &'a dyn CardRepository,
    pub models: &'a dyn ModelRepository,
    pub studies: &'a dyn Studies,
    pub scheduler: &'a dyn Scheduler,
    pub trainer: &'a dyn ModelTrainer,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Tuning<'a> {
    pub(crate) ports: TuningPorts<'a>,
    policy: TuningPolicy,
}

impl<'a> Tuning<'a> {
    pub fn new(ports: TuningPorts<'a>) -> Self {
        Self {
            ports,
            policy: TuningPolicy::default(),
        }
    }

    pub fn with_policy(self, policy: TuningPolicy) -> Self {
        Self { policy, ..self }
    }

    pub fn active(&self, space: SpaceId) -> Result<ModelVersion, TuningError> {
        self.readable(space)?;
        resolve(self.ports.models, self.ports.cards, self.ports.scheduler, space)
    }

    // Keeps every date, and run again it finishes what an interrupted activation left behind.
    pub fn settle(&self, space: SpaceId) -> Result<usize, TuningError> {
        let version = self.active(space)?;
        let cards = Cards::new(Ports {
            repository: self.ports.cards,
            studies: self.ports.studies,
            scheduler: self.ports.scheduler,
            clock: self.ports.clock,
            ids: self.ports.ids,
        });
        Ok(cards.recalculate(space, &version.model)?)
    }

    // For the opening of the app. A study that fails does not hold back the others.
    pub fn settle_all(&self) -> Result<usize, TuningError> {
        let mut changed = 0;
        let mut failure = None;
        for space in self.ports.studies.active_studies().map_err(CardError::from)? {
            match self.settle(space) {
                Ok(count) => changed += count,
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        failure.map_or(Ok(changed), Err)
    }

    pub fn automatic(&self, space: SpaceId) -> Result<bool, TuningError> {
        self.readable(space)?;
        Ok(self.ports.models.automatic(space)?)
    }

    pub fn set_automatic(&self, space: SpaceId, on: bool) -> Result<(), TuningError> {
        self.writable(space)?;
        if !on && !self.ports.models.activations()?.iter().any(|one| one.space == space) {
            let version = self.active(space)?;
            self.ports.models.activate(&Activation {
                space,
                at: now(self.ports.clock),
                cause: Cause::Pinned,
                previous: version.clone(),
                version,
            })?;
        }
        Ok(self.ports.models.set_automatic(space, on)?)
    }

    pub fn missing(&self, space: SpaceId) -> Result<u32, TuningError> {
        self.readable(space)?;
        let sequences = sequences(&self.history(space)?);
        Ok(self.policy.missing(count(scored(&sequences))))
    }

    pub fn evaluate(&self, space: SpaceId) -> Result<Outcome, TuningError> {
        self.writable(space)?;
        if !self.ports.models.automatic(space)? {
            return Ok(Outcome::Disabled);
        }
        let at = now(self.ports.clock);
        let evaluated = self.ports.models.evaluations(space)?.last().map(|last| last.at);
        let attempted = self.ports.models.last_attempt(space)?;
        let next = evaluated
            .map(|last| last.saturating_add(self.policy.interval))
            .max(attempted.map(|last| last.saturating_add(self.policy.retry)));
        if let Some(next) = next
            && at < next
        {
            return Ok(Outcome::NotDue { next });
        }
        let study = sequences(&self.history(space)?);
        let mut times: Vec<OffsetDateTime> = scored(&study).map(|review| review.at).collect();
        times.sort_unstable();
        let total = count(times.iter());
        let missing = self.policy.missing(total);
        if missing > 0 {
            return Ok(Outcome::NotEnough { missing });
        }
        let first = times.len() - TuningPolicy::validation_of(total) as usize;
        let Some(&cut) = times.get(first) else {
            return Ok(Outcome::NotEnough { missing });
        };
        // Reviews sharing the instant of the cut all go to the validation.
        let training = count(times.iter().filter(|&&time| time < cut));
        let validation = total - training;
        if training < self.policy.min_training {
            let missing = self.policy.min_training - training;
            return Ok(Outcome::NotEnough { missing });
        }
        let mut others = Vec::new();
        for other in self.ports.studies.active_studies().map_err(CardError::from)? {
            if other != space {
                others.extend(sequences(&self.history(other)?));
            }
        }
        let active = self.active(space)?;
        self.ports.models.set_last_attempt(space, at)?;
        let comparison = self.ports.trainer.compare(Trial {
            study: &study,
            others: &others,
            cut,
            active: &active.model,
        })?;
        let general_training = training + count(scored(&others).filter(|review| review.at < cut));
        // A tie goes to the general model: splitting too early predicts worse.
        let (level, best) = if comparison.study.log_loss < comparison.general.log_loss {
            (Level::Study, comparison.study)
        } else {
            (Level::General, comparison.general)
        };
        let version = if best.difference.high < 0.0 {
            let mut data = study;
            if level == Level::General {
                data.append(&mut others);
            }
            Some(self.fit(level, &data)?)
        } else {
            None
        };
        let evaluation = Evaluation {
            space,
            at,
            cut,
            training,
            general_training,
            validation,
            active: active.model.clone(),
            comparison,
            activated: version.as_ref().map(|version| version.model.id.clone()),
        };
        let activation = version.map(|version| Activation {
            space,
            at,
            cause: Cause::Evaluation,
            version,
            previous: active,
        });
        self.ports.models.record(&evaluation, activation.as_ref())?;
        if activation.is_none() {
            return Ok(Outcome::Kept(evaluation));
        }
        self.settle(space)?;
        Ok(Outcome::Activated(evaluation))
    }

    pub fn evaluations(&self, space: SpaceId) -> Result<Vec<Evaluation>, TuningError> {
        self.readable(space)?;
        Ok(self.ports.models.evaluations(space)?)
    }

    pub fn activations(&self, space: SpaceId) -> Result<Vec<Activation>, TuningError> {
        self.readable(space)?;
        let mut activations = self.ports.models.activations()?;
        activations.retain(|one| one.space == space);
        Ok(activations)
    }

    pub fn versions(&self, space: SpaceId) -> Result<Vec<ModelVersion>, TuningError> {
        let mut versions = vec![self.default_version()];
        let used = self.activations(space)?;
        let mut seen: BTreeSet<ModelId> = versions.iter().map(|one| one.model.id.clone()).collect();
        for version in used.into_iter().flat_map(|one| [one.previous, one.version]) {
            if seen.insert(version.model.id.clone()) {
                versions.push(version);
            }
        }
        Ok(versions)
    }

    pub fn restore(&self, space: SpaceId, id: &ModelId) -> Result<(), TuningError> {
        self.writable(space)?;
        let version = self.versions(space)?.into_iter().find(|one| one.model.id == *id);
        let version = version.ok_or(TuningError::ModelNotFound)?;
        let previous = self.active(space)?;
        self.ports.models.activate(&Activation {
            space,
            at: now(self.ports.clock),
            cause: Cause::Restored,
            version,
            previous,
        })?;
        self.settle(space)?;
        Ok(())
    }

    fn fit(&self, level: Level, data: &[ReviewSequence]) -> Result<ModelVersion, TuningError> {
        let fitted = self.ports.trainer.fit(data)?;
        let kind = if level == Level::Study { "estudo" } else { "geral" };
        let id = format!("{}/{kind}/{}", fitted.algorithm, self.ports.ids.next_id());
        let id = id.parse().map_err(CardError::from)?;
        Ok(ModelVersion {
            level,
            model: MemoryModel {
                id,
                algorithm: fitted.algorithm,
                parameters: fitted.parameters,
            },
        })
    }

    fn default_version(&self) -> ModelVersion {
        default_version(self.ports.scheduler)
    }

    pub(crate) fn history(&self, space: SpaceId) -> Result<Vec<LogEntry>, CardError> {
        Ok(self.ports.cards.history(space)?)
    }

    pub(crate) fn readable(&self, space: SpaceId) -> Result<StudyState, CardError> {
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
}

fn default_version(scheduler: &dyn Scheduler) -> ModelVersion {
    ModelVersion {
        level: Level::Default,
        model: scheduler.default_model(),
    }
}

// The model a study's next answer uses.
pub(crate) fn resolve(
    models: &dyn ModelRepository,
    cards: &dyn CardRepository,
    scheduler: &dyn Scheduler,
    space: SpaceId,
) -> Result<ModelVersion, TuningError> {
    let activations = models.activations()?;
    if activations.is_empty() {
        return Ok(default_version(scheduler));
    }
    if let Some(chosen) = activations.iter().rev().find(|one| one.space == space) {
        return Ok(chosen.version.clone());
    }
    let last = cards.latest_answer(&[space]).map_err(CardError::from)?;
    let known = match last.as_ref().map(|entry| &entry.entry) {
        Some(Entry::Answer(answer)) => activations
            .iter()
            .map(|one| &one.version)
            .find(|one| one.model.id == answer.model),
        _ => general(&activations),
    };
    Ok(known.cloned().unwrap_or_else(|| default_version(scheduler)))
}

// The general model in use: the latest among the models the studies have chosen now.
fn general(activations: &[Activation]) -> Option<&ModelVersion> {
    let mut seen = BTreeSet::new();
    activations
        .iter()
        .rev()
        .filter(|one| seen.insert(one.space))
        .map(|one| &one.version)
        .find(|version| version.level == Level::General)
}

fn sequences(history: &[LogEntry]) -> Vec<ReviewSequence> {
    let undone: BTreeSet<ReviewId> = history
        .iter()
        .filter_map(|entry| match entry.entry {
            Entry::Undo { answer } => Some(answer),
            Entry::Answer(_) => None,
        })
        .collect();
    let mut units: BTreeMap<UnitId, Vec<PastReview>> = BTreeMap::new();
    for entry in history {
        match &entry.entry {
            Entry::Answer(answer) if !undone.contains(&entry.id) => {
                units.entry(entry.unit).or_default().push(PastReview {
                    at: entry.at,
                    rating: answer.rating,
                })
            }
            _ => {}
        }
    }
    units
        .into_iter()
        .map(|(unit, reviews)| ReviewSequence { unit, reviews })
        .collect()
}

fn scored(sequences: &[ReviewSequence]) -> impl Iterator<Item = &PastReview> {
    sequences.iter().flat_map(|sequence| sequence.reviews.iter().skip(1))
}

fn count<T>(items: impl Iterator<Item = T>) -> u32 {
    u32::try_from(items.count()).unwrap_or(u32::MAX)
}
