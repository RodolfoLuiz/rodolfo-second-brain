#![cfg(test)]

use testkit::{InMemoryBlobs, InMemoryNotes, InMemorySpaces, blob_store_contract, note_repository_contract};

fn store() -> (impl Fn() -> (InMemorySpaces, InMemoryNotes), ()) {
    let shared = (InMemorySpaces::default(), InMemoryNotes::default());
    (move || shared.clone(), ())
}

fn blobs() -> (impl Fn() -> InMemoryBlobs, ()) {
    (InMemoryBlobs::default, ())
}

note_repository_contract!(store());

mod blob_store {
    use super::*;

    blob_store_contract!(blobs());
}
