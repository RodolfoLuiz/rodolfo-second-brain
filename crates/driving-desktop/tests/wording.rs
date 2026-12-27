#![cfg(test)]

use driving_desktop::wording::{note_message, sentence, space_message};
use kernel::BlobError;
use notes::{ExportError, NoteError, NoteRepositoryError, ReachError, TargetError};
use spaces::{SpaceError, SpaceRepositoryError};

#[test]
fn messages_are_whole_sentences() {
    assert_eq!(sentence("o editor não respondeu."), "O editor não respondeu.");
    assert_eq!(sentence("há um conflito a resolver"), "Há um conflito a resolver.");
    assert_eq!(sentence(""), "");
    assert_eq!(
        note_message(&NoteError::EmptyTitle),
        "O título da nota não pode ficar vazio."
    );
    assert_eq!(space_message(&SpaceError::NotFound), "Espaço não encontrado.");
}

#[test]
fn causes_written_by_the_system_are_not_shown() {
    let raw = "database or disk is full";
    let notes = [
        NoteError::Repository(NoteRepositoryError::Storage(raw.to_owned())),
        NoteError::Reach(ReachError::Unavailable(raw.to_owned())),
        NoteError::Blob(BlobError::Storage(raw.to_owned())),
        NoteError::Export(ExportError::Target(TargetError::Io(raw.to_owned()))),
    ];
    let space = SpaceError::Repository(SpaceRepositoryError::Storage(raw.to_owned()));
    for message in notes.iter().map(note_message).chain([space_message(&space)]) {
        assert!(!message.contains(raw), "{message}");
        assert!(message.starts_with("Não foi possível"), "{message}");
        assert!(message.ends_with('.'), "{message}");
    }
}
