#![cfg(test)]

use testkit::{InMemoryCards, InMemorySpaces, card_repository_contract};

fn store() -> (impl Fn() -> (InMemorySpaces, InMemoryCards), ()) {
    let spaces = InMemorySpaces::default();
    let cards = InMemoryCards::default();
    (move || (spaces.clone(), cards.clone()), ())
}

card_repository_contract!(store());
