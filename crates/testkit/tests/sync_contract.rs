#![cfg(test)]

use testkit::{InMemoryCards, InMemoryDrafts, InMemorySpaces, sync_repository_contract};

fn store() -> (impl Fn() -> (InMemorySpaces, InMemoryDrafts, InMemoryDrafts), ()) {
    let spaces = InMemorySpaces::default();
    let drafts = InMemoryDrafts::new(InMemoryCards::default());
    (move || (spaces.clone(), drafts.clone(), drafts.clone()), ())
}

sync_repository_contract!(store());
