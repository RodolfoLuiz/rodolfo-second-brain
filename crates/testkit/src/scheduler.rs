use cards::{Answers, Forecast, MemoryModel, MemoryState, Previous, Projection, Retention, Scheduler, SchedulerError};

#[derive(Debug, Default, Clone, Copy)]
pub struct FakeScheduler;

impl Scheduler for FakeScheduler {
    fn default_model(&self) -> MemoryModel {
        let Ok(id) = "falso/1".parse() else {
            unreachable!("a fixed identifier");
        };
        MemoryModel {
            id,
            algorithm: "falso".to_owned(),
            parameters: vec![1.0, 2.5],
        }
    }

    fn forecast(
        &self,
        model: &MemoryModel,
        previous: Option<Previous>,
        retention: Retention,
    ) -> Result<Forecast, SchedulerError> {
        let Some(&scale) = model.parameters.first() else {
            return Err(SchedulerError::InvalidModel);
        };
        let elapsed = previous.map_or(0.0, |previous| previous.elapsed.as_seconds_f32() / 86_400.0);
        let projection = |first: f32, growth: f32| {
            let stability = previous.map_or(first, |previous| previous.memory.stability * growth + elapsed * 0.1);
            let stability = (stability * scale).max(0.1);
            Projection {
                memory: MemoryState {
                    stability,
                    difficulty: 5.0,
                    short_stability: stability,
                },
                days: stability * ((1.0 - retention.value()) * 10.0) as f32,
            }
        };
        Ok(Forecast {
            recall: previous.map(|previous| 1.0 / (1.0 + elapsed / previous.memory.stability)),
            answers: Answers {
                again: projection(0.5, 0.2),
                hard: projection(1.0, 1.2),
                good: projection(3.0, 2.0),
                easy: projection(8.0, 3.0),
            },
        })
    }
}
