#![cfg(test)]

use adapter_sqlite::{Database, SqliteBrain, SqliteSpaces};
use brain::{Chunk, ChunkIndex, Model, ModelName, SpaceHits};
use kernel::SpaceId;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use tempfile::TempDir;
use testkit::SequentialIds;
use testkit::contract::brain::BrainWorld;

const WORDS: [&str; 6] = ["modelo", "atenção", "gradiente", "verbo", "linear", "de"];
const QUESTIONS: [&str; 4] = ["modelo", "atencao gradiente", "o modelo de atenção", "linear verbo"];

struct Studies {
    world: BrainWorld<SqliteBrain, SqliteSpaces>,
    ml: SpaceId,
    french: SpaceId,
    model: Model,
    _dir: TempDir,
}

fn studies() -> Studies {
    let dir = tempfile::tempdir().expect("tempdir");
    let database = Database::open(&dir.path().join("brain.db")).expect("open");
    let world = BrainWorld {
        brain: database.brain(),
        spaces: database.spaces(),
        ids: SequentialIds::default(),
    };
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    let model = Model {
        name: ModelName("m".to_owned()),
        dimensions: 3,
    };
    world.brain.register_model(&model).expect("model");
    let studies = Studies {
        world,
        ml,
        french,
        model,
        _dir: dir,
    };
    for (body, vector) in [
        ("o modelo de atenção", [1.0, 0.2, 0.0]),
        ("modelo modelo linear e mais nada", [0.5, 0.5, 0.0]),
        ("gradiente do modelo", [0.0, 1.0, 0.3]),
        ("um verbo de ligação", [0.0, 0.1, 1.0]),
    ] {
        studies.add(ml, body, vector);
    }
    studies
}

impl Studies {
    fn add(&self, space: SpaceId, body: &str, vector: [f32; 3]) -> Chunk {
        let chunk = self.world.index(space, body).expect("index");
        let vectors = [(chunk.clone(), vector.to_vec())];
        self.world
            .brain
            .store_vectors(space, &self.model.name, &vectors)
            .expect("vector");
        chunk
    }

    fn ranking(&self, space: SpaceId) -> Vec<Vec<SpaceHits>> {
        let scope = self.world.scope(space);
        let brain = &self.world.brain;
        let text = QUESTIONS.map(|question| brain.search_text(&scope, question, 3).expect("text"));
        let vector = brain.search_vectors(&scope, &self.model.name, &[1.0, 0.3, 0.1], 3);
        text.into_iter().chain([vector.expect("vectors")]).collect()
    }
}

#[test]
fn ranking_independente() {
    let studies = studies();
    let before = studies.ranking(studies.ml);
    assert!(before.iter().all(|lists| !lists[0].hits.is_empty()));

    let added: Vec<Chunk> = (0..300)
        .map(|index| studies.add(studies.french, &format!("modelo de atenção {index}"), [1.0, 0.3, 0.1]))
        .collect();
    assert_eq!(studies.ranking(studies.ml), before);
    for chunk in &added[..150] {
        studies
            .world
            .brain
            .remove(studies.french, &chunk.source)
            .expect("remove");
    }
    assert_eq!(studies.ranking(studies.ml), before);
}

#[derive(Debug, Clone)]
enum Change {
    Add(Vec<usize>, [u8; 3]),
    Remove(usize),
    Rewrite(usize, Vec<usize>),
}

fn words() -> impl Strategy<Value = Vec<usize>> {
    prop::collection::vec(0..WORDS.len(), 1..8)
}

fn changes() -> impl Strategy<Value = Vec<Change>> {
    let change = prop_oneof![
        3 => (words(), prop::array::uniform3(1_u8..5)).prop_map(|(body, vector)| Change::Add(body, vector)),
        1 => (0_usize..40).prop_map(Change::Remove),
        1 => (0_usize..40, words()).prop_map(|(index, body)| Change::Rewrite(index, body)),
    ];
    prop::collection::vec(change, 1..30)
}

fn body(words: &[usize]) -> String {
    words.iter().map(|word| WORDS[*word]).collect::<Vec<_>>().join(" ")
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn changing_one_space_changes_no_order_and_no_score_in_another(changes in changes()) {
        let studies = studies();
        let before = studies.ranking(studies.ml);
        prop_assert!(before.iter().all(|lists| !lists[0].hits.is_empty()));
        let mut theirs: Vec<Chunk> = Vec::new();

        for change in changes {
            let brain = &studies.world.brain;
            match change {
                Change::Add(words, vector) => {
                    theirs.push(studies.add(studies.french, &body(&words), vector.map(f32::from)));
                }
                Change::Remove(index) if !theirs.is_empty() => {
                    let chunk = theirs.remove(index % theirs.len());
                    brain.remove(chunk.space, &chunk.source).map_err(|e| TestCaseError::fail(e.to_string()))?;
                }
                Change::Rewrite(index, words) if !theirs.is_empty() => {
                    let index = index % theirs.len();
                    theirs[index].body = body(&words);
                    let chunk = &theirs[index];
                    brain
                        .replace(chunk.space, &chunk.source, std::slice::from_ref(chunk))
                        .map_err(|e| TestCaseError::fail(e.to_string()))?;
                }
                Change::Remove(_) | Change::Rewrite(..) => {}
            }
            prop_assert_eq!(&studies.ranking(studies.ml), &before);
        }
    }
}

fn questions() -> impl Strategy<Value = String> {
    let syntax = prop::sample::select(vec![
        "AND", "OR", "NOT", "NEAR(", ")", "\"", "*", "^", ":", "+", "-", "{", "}", "title:", "'", " ", "\u{0}", "é",
        "ⅷ", "ⓐ", "\u{301}", "modelo",
    ]);
    prop_oneof![
        prop::collection::vec(syntax, 0..24).prop_map(|parts| parts.concat()),
        any::<String>(),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn no_question_is_read_as_search_syntax(asked in prop::collection::vec(questions(), 1..6)) {
        let studies = studies();
        let scope = studies.world.scope(studies.ml);
        for question in asked {
            let found = studies.world.brain.search_text(&scope, &question, 10);
            prop_assert!(found.is_ok(), "{question:?}: {found:?}");
        }
    }
}
