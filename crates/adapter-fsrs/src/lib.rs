mod training;

use cards::{Answers, Forecast, MemoryModel, MemoryState, Previous, Projection, Retention, Scheduler, SchedulerError};
use fsrs::{DEFAULT_PARAMETERS, FSRS, ItemState};

pub use training::{FsrsTrainer, TrainingSet, paired_difference, training_set};

const ALGORITHM: &str = "fsrs-7";
const DEFAULT_ID: &str = "fsrs-7/padrao-crate-7.0.0";
const SECONDS_PER_DAY: f32 = 86_400.0;

#[derive(Debug, Clone, Copy, Default)]
pub struct FsrsScheduler;

fn build(model: &MemoryModel) -> Result<FSRS, SchedulerError> {
    // The crate reads an empty or shorter list as defaults or as FSRS-6.
    if model.algorithm != ALGORITHM || model.parameters.len() != DEFAULT_PARAMETERS.len() {
        return Err(SchedulerError::InvalidModel);
    }
    FSRS::new(&model.parameters).map_err(|_| SchedulerError::InvalidModel)
}

fn projection(state: ItemState) -> Projection {
    Projection {
        memory: MemoryState {
            stability: state.memory.stability,
            difficulty: state.memory.difficulty,
            short_stability: state.memory.stability_fast,
        },
        days: state.interval,
    }
}

impl Scheduler for FsrsScheduler {
    fn default_model(&self) -> MemoryModel {
        let Ok(id) = DEFAULT_ID.parse() else {
            unreachable!("a fixed identifier");
        };
        MemoryModel {
            id,
            algorithm: ALGORITHM.to_owned(),
            parameters: DEFAULT_PARAMETERS.to_vec(),
        }
    }

    fn forecast(
        &self,
        model: &MemoryModel,
        previous: Option<Previous>,
        retention: Retention,
    ) -> Result<Forecast, SchedulerError> {
        let fsrs = build(model)?;
        let memory = previous.map(|previous| fsrs::MemoryState {
            stability: previous.memory.stability,
            difficulty: previous.memory.difficulty,
            stability_fast: previous.memory.short_stability,
        });
        let elapsed = previous.map_or(0.0, |previous| previous.elapsed.as_seconds_f32() / SECONDS_PER_DAY);
        let next = fsrs
            .next_states_with_elapsed_days(memory, retention.value() as f32, elapsed)
            .map_err(|_| SchedulerError::Calculation)?;
        Ok(Forecast {
            recall: memory.map(|memory| fsrs.current_retrievability(memory, elapsed)),
            answers: Answers {
                again: projection(next.again),
                hard: projection(next.hard),
                good: projection(next.good),
                easy: projection(next.easy),
            },
        })
    }
}
