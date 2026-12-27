#![cfg(test)]

use testkit::{
    Behavior, FakeProvider, card_generator_contract, concept_extractor_contract, delegating_card_generator_contract,
};

fn open(behavior: Behavior) -> (FakeProvider, ()) {
    (FakeProvider::answering([behavior]), ())
}

mod cards {
    use super::*;

    card_generator_contract!(open);
}

mod concepts {
    use super::*;

    concept_extractor_contract!(open);
}

mod delegating {
    use super::*;

    delegating_card_generator_contract!(open);
}
