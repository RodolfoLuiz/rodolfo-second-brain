#![cfg(test)]

use testkit::contract::brain::BrainWorld;
use testkit::{InMemoryBrain, InMemorySpaces, SequentialIds, brain_contract};

fn world() -> (BrainWorld<InMemoryBrain, InMemorySpaces>, ()) {
    let world = BrainWorld {
        brain: InMemoryBrain::default(),
        spaces: InMemorySpaces::default(),
        ids: SequentialIds::default(),
    };
    (world, ())
}

brain_contract!(world());
