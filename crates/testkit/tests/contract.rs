#![cfg(test)]

use testkit::{InMemorySpaces, space_repository_contract};

fn store() -> (impl Fn() -> InMemorySpaces, ()) {
    let shared = InMemorySpaces::default();
    (move || shared.clone(), ())
}

space_repository_contract!(store());
