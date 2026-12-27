#![cfg(test)]

use testkit::{InMemoryModels, InMemorySpaces, model_repository_contract};

fn store() -> (impl Fn() -> (InMemorySpaces, InMemoryModels), ()) {
    (|| (InMemorySpaces::default(), InMemoryModels::default()), ())
}

model_repository_contract!(store());
