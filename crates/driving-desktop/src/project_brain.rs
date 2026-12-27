use std::collections::BTreeMap;

use kernel::{NoteId, Sha256, SourceRef, SpaceId};
use projects::BrainState;
use sync::{Brain, note_fingerprint};

use crate::services::Services;
use crate::wording::project_message;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Project,
    Notes(Vec<NoteId>),
}

fn failed(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn fingerprints(services: &Services, space: SpaceId) -> Result<BTreeMap<NoteId, Sha256>, String> {
    let notes = services.notes.in_space(space).map_err(failed)?;
    Ok(notes
        .iter()
        .filter(|note| !note.is_trashed())
        .map(|note| (note.id, note_fingerprint(note.title.as_str(), note.body.as_str())))
        .collect())
}

// The notes the brain still holds although they left the project, whatever was noted about them.
fn gone(services: &Services, space: SpaceId, live: &BTreeMap<NoteId, Sha256>) -> Result<Vec<NoteId>, String> {
    let held = services.assistant.index.sources(space).map_err(failed)?;
    Ok(held
        .into_iter()
        .filter_map(|source| match source {
            SourceRef::Note { note } if !live.contains_key(&note) => Some(note),
            _ => None,
        })
        .collect())
}

pub fn states(services: &Services, space: SpaceId) -> Result<Vec<(NoteId, BrainState)>, String> {
    let live = fingerprints(services, space)?;
    let current: Vec<(NoteId, Sha256)> = live.iter().map(|(&note, &print)| (note, print)).collect();
    let mut states = services
        .projects()
        .brain_states(space, &current)
        .map_err(|error| project_message(&error))?;
    states.retain(|(note, _)| live.contains_key(note));
    states.extend(
        gone(services, space, &live)?
            .into_iter()
            .map(|note| (note, BrainState::Removed)),
    );
    Ok(states)
}

// Only what is asked for reaches the brain; recording the whole project also takes out what left it.
pub fn record(services: &Services, space: SpaceId, choice: &Choice) -> Result<(), String> {
    let projects = services.projects();
    let refused = |error| project_message(&error);
    // Writes nothing: refuses a space that is not an active project before the brain is touched.
    projects.record(space, &[]).map_err(refused)?;
    let live = fingerprints(services, space)?;
    let chosen: Vec<NoteId> = match choice {
        Choice::Project => live.keys().copied().collect(),
        Choice::Notes(notes) => notes.clone(),
    };
    let written: Vec<(NoteId, Sha256)> = chosen
        .iter()
        .map(|note| live.get(note).map(|print| (*note, *print)))
        .collect::<Option<_>>()
        .ok_or_else(|| "Uma das notas escolhidas não está mais neste projeto.".to_owned())?;
    let sources: Vec<SourceRef> = written.iter().map(|(note, _)| SourceRef::note(*note)).collect();
    services
        .assistant
        .brain(|brain| brain.record(space, &sources))
        .map_err(failed)?;
    if *choice == Choice::Project {
        let left: Vec<SourceRef> = gone(services, space, &live)?.into_iter().map(SourceRef::note).collect();
        services
            .assistant
            .brain(|brain| brain.retire(space, &left))
            .map_err(failed)?;
    }
    projects.record(space, &written).map_err(refused)
}
