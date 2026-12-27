use std::collections::BTreeSet;

use kernel::ReviewId;

use crate::{CardState, Entry, LogEntry, MemoryModel, Retention, Scheduler, SchedulerError};

// Dates come from the recorded intervals; the model only rebuilds the memory, which ignores retention.
pub fn replay(
    scheduler: &dyn Scheduler,
    model: &MemoryModel,
    history: &[LogEntry],
) -> Result<Option<CardState>, SchedulerError> {
    let undone: BTreeSet<ReviewId> = history
        .iter()
        .filter_map(|entry| match entry.entry {
            Entry::Undo { answer } => Some(answer),
            Entry::Answer(_) => None,
        })
        .collect();
    let mut state: Option<CardState> = None;
    for entry in history {
        let Entry::Answer(answer) = &entry.entry else {
            continue;
        };
        if undone.contains(&entry.id) {
            continue;
        }
        let previous = state.as_ref().map(|state| state.previous_at(entry.at));
        let forecast = scheduler.forecast(model, previous, Retention::DEFAULT)?;
        let memory = forecast.answers.get(answer.rating).memory;
        let model = model.id.clone();
        state = Some(CardState::after(
            memory,
            model,
            entry.at,
            entry.study_day,
            answer.interval,
        ));
    }
    Ok(state)
}
