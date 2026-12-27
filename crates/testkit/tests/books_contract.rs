#![cfg(test)]

use testkit::{InMemoryBooks, InMemorySpaces, book_repository_contract};

fn store() -> (impl Fn() -> (InMemorySpaces, InMemoryBooks), ()) {
    let shared = (InMemorySpaces::default(), InMemoryBooks::default());
    (move || shared.clone(), ())
}

book_repository_contract!(store());
