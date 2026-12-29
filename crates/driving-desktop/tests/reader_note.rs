#![cfg(test)]

mod support;

use driving_desktop::reader::note::MarkNote;
use reading::{Color, Mark, NewMark, ReadingError};
use support::{World, anchor};

#[test]
fn the_note_of_a_mark_saves_only_what_changed_and_never_drops_the_other_text() {
    let world = World::new();
    let ml = world.spaces.study("ML");
    let book = world.add(ml, b"um livro").book.sha256;
    let reading = world.library.reading();
    let new = NewMark {
        mark: Mark::Highlight(Color::Yellow),
        anchor: &anchor("trecho"),
        note: None,
        class: None,
    };
    let mark = reading.mark(ml, book, new).expect("mark");
    let mut draft = MarkNote::open(&mark);
    assert!(!draft.is_dirty());
    draft.text = "minha nota".to_owned();
    assert!(draft.is_dirty());
    draft.save(&reading, ml).expect("saved");
    assert_eq!(
        reading
            .annotation(ml, mark.id)
            .expect("mark")
            .note
            .expect("note")
            .as_str(),
        "minha nota"
    );
    assert!(!draft.is_dirty());

    let stored = reading.annotation(ml, mark.id).expect("mark");
    reading
        .set_note(ml, mark.id, stored.revision, Some("escrita por fora"))
        .expect("other writer");
    draft.text = "minha nota 2".to_owned();
    assert_eq!(draft.save(&reading, ml), Err(ReadingError::Conflict));
    assert!(draft.conflict && draft.is_dirty());
    draft.merge(&reading, ml).expect("merged");
    let kept = reading.annotation(ml, mark.id).expect("mark").note.expect("note");
    assert!(kept.as_str().contains("escrita por fora") && kept.as_str().contains("minha nota 2"));
    assert_eq!(draft.text, kept.as_str());
    assert!(!draft.conflict && !draft.is_dirty());
}

#[test]
fn a_blank_note_is_not_a_pending_change() {
    let world = World::new();
    let ml = world.spaces.study("ML");
    let book = world.add(ml, b"um livro").book.sha256;
    let reading = world.library.reading();
    let new = NewMark {
        mark: Mark::Underline,
        anchor: &anchor("trecho"),
        note: None,
        class: None,
    };
    let mark = reading.mark(ml, book, new).expect("mark");
    let mut draft = MarkNote::open(&mark);
    draft.text = "  \n".to_owned();
    draft.save(&reading, ml).expect("saved");
    assert!(!draft.is_dirty());
}
