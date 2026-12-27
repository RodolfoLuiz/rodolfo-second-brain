use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cards::{
    Activation, Candidate, Comparison, Difference, Evaluation, Fitted, MemoryModel, ModelId, ModelRepository,
    ModelRepositoryError, ModelTrainer, ReviewSequence, TrainerError, Trial,
};
use kernel::SpaceId;
use time::OffsetDateTime;

type Outcome<T> = Result<T, ModelRepositoryError>;

#[derive(Debug, Default)]
struct Stored {
    manual: BTreeSet<SpaceId>,
    attempts: BTreeMap<SpaceId, OffsetDateTime>,
    models: BTreeMap<ModelId, MemoryModel>,
    evaluations: Vec<Evaluation>,
    activations: Vec<Activation>,
}

impl Stored {
    // Refuses the whole write when a named version already exists with other contents.
    fn keep<'a>(&mut self, named: impl IntoIterator<Item = &'a MemoryModel>) -> Outcome<()> {
        let mut models = self.models.clone();
        for model in named {
            if models.entry(model.id.clone()).or_insert_with(|| model.clone()) != model {
                return Err(ModelRepositoryError::Storage(
                    "o modelo já existe com outros parâmetros".to_owned(),
                ));
            }
        }
        self.models = models;
        Ok(())
    }
}

fn named(activation: &Activation) -> [&MemoryModel; 2] {
    [&activation.version.model, &activation.previous.model]
}

#[derive(Debug, Default)]
pub struct InMemoryModels {
    state: Mutex<Stored>,
}

impl InMemoryModels {
    fn lock(&self) -> MutexGuard<'_, Stored> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ModelRepository for InMemoryModels {
    fn automatic(&self, space: SpaceId) -> Outcome<bool> {
        Ok(!self.lock().manual.contains(&space))
    }

    fn set_automatic(&self, space: SpaceId, on: bool) -> Outcome<()> {
        let mut state = self.lock();
        if on {
            state.manual.remove(&space);
        } else {
            state.manual.insert(space);
        }
        Ok(())
    }

    fn last_attempt(&self, space: SpaceId) -> Outcome<Option<OffsetDateTime>> {
        Ok(self.lock().attempts.get(&space).copied())
    }

    fn set_last_attempt(&self, space: SpaceId, at: OffsetDateTime) -> Outcome<()> {
        self.lock().attempts.insert(space, at);
        Ok(())
    }

    fn evaluations(&self, space: SpaceId) -> Outcome<Vec<Evaluation>> {
        let state = self.lock();
        Ok(state
            .evaluations
            .iter()
            .filter(|one| one.space == space)
            .cloned()
            .collect())
    }

    fn activations(&self) -> Outcome<Vec<Activation>> {
        Ok(self.lock().activations.clone())
    }

    fn activate(&self, activation: &Activation) -> Outcome<()> {
        let mut state = self.lock();
        state.keep(named(activation))?;
        state.activations.push(activation.clone());
        Ok(())
    }

    fn record(&self, evaluation: &Evaluation, activation: Option<&Activation>) -> Outcome<()> {
        let mut state = self.lock();
        let chosen = activation.into_iter().flat_map(named);
        state.keep(chosen.chain([&evaluation.active]))?;
        state.evaluations.push(evaluation.clone());
        state.activations.extend(activation.cloned());
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct SeenTrial {
    pub study: Vec<ReviewSequence>,
    pub others: Vec<ReviewSequence>,
    pub cut: OffsetDateTime,
    pub active: MemoryModel,
}

#[derive(Debug)]
struct Script {
    comparison: Comparison,
    trials: Vec<SeenTrial>,
    fitted: Vec<usize>,
    failing: bool,
}

#[derive(Debug)]
pub struct FakeTrainer {
    script: Mutex<Script>,
}

fn candidate(mean: f64, low: f64, high: f64) -> Candidate {
    Candidate {
        log_loss: 0.4 + mean,
        difference: Difference { mean, low, high },
    }
}

fn comparison(general: Candidate, study: Candidate) -> Comparison {
    Comparison {
        active_log_loss: 0.4,
        general,
        study,
    }
}

impl Default for FakeTrainer {
    fn default() -> Self {
        let same = candidate(0.0, 0.0, 0.0);
        Self {
            script: Mutex::new(Script {
                comparison: comparison(same, same),
                trials: Vec::new(),
                fitted: Vec::new(),
                failing: false,
            }),
        }
    }
}

impl FakeTrainer {
    pub const FITTED: [f32; 2] = [2.0, 2.5];

    pub fn general_wins(&self) {
        self.answer(candidate(-0.05, -0.08, -0.02), candidate(-0.03, -0.06, -0.01));
    }

    pub fn study_wins(&self) {
        self.answer(candidate(-0.03, -0.06, -0.01), candidate(-0.05, -0.08, -0.02));
    }

    pub fn better_by_chance(&self) {
        self.answer(candidate(-0.02, -0.05, 0.01), candidate(-0.03, -0.07, 0.0));
    }

    pub fn fails(&self) {
        self.lock().failing = true;
    }

    pub fn trials(&self) -> Vec<SeenTrial> {
        self.lock().trials.clone()
    }

    pub fn fitted(&self) -> Vec<usize> {
        self.lock().fitted.clone()
    }

    fn answer(&self, general: Candidate, study: Candidate) {
        self.lock().comparison = comparison(general, study);
    }

    fn lock(&self) -> MutexGuard<'_, Script> {
        self.script.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ModelTrainer for FakeTrainer {
    fn compare(&self, trial: Trial<'_>) -> Result<Comparison, TrainerError> {
        let mut script = self.lock();
        script.trials.push(SeenTrial {
            study: trial.study.to_vec(),
            others: trial.others.to_vec(),
            cut: trial.cut,
            active: trial.active.clone(),
        });
        if script.failing {
            return Err(TrainerError::Failed("falha simulada".to_owned()));
        }
        Ok(script.comparison)
    }

    fn fit(&self, sequences: &[ReviewSequence]) -> Result<Fitted, TrainerError> {
        self.lock().fitted.push(sequences.len());
        Ok(Fitted {
            algorithm: "falso".to_owned(),
            parameters: Self::FITTED.to_vec(),
        })
    }
}
