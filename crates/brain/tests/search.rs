#![cfg(test)]

use brain::{ChunkIndex, IndexError, Model, ModelName, QueryVector, RESULTS, Search};
use testkit::contract::brain::BrainWorld;
use testkit::{InMemoryBrain, InMemorySpaces, SequentialIds};

fn world() -> BrainWorld<InMemoryBrain, InMemorySpaces> {
    BrainWorld {
        brain: InMemoryBrain::default(),
        spaces: InMemorySpaces::default(),
        ids: SequentialIds::default(),
    }
}

#[test]
fn results_of_linked_spaces_are_combined_and_each_tells_its_space() -> Result<(), IndexError> {
    let world = world();
    let (ml, stats) = (world.study("ML"), world.study("Estatística"));
    world.link(ml, stats);
    let ours = world.index(ml, "variância do estimador")?;
    let theirs = world.index(stats, "variância amostral")?;

    let found = Search::new(&world.brain).run(&world.scope(ml), "variância", None)?;

    assert_eq!(found.len(), 2);
    assert!(found.iter().any(|one| one.chunk == ours && one.chunk.space == ml));
    assert!(found.iter().any(|one| one.chunk == theirs && one.chunk.space == stats));
    Ok(())
}

#[test]
fn text_and_meaning_are_fused_into_one_list() -> Result<(), IndexError> {
    let world = world();
    let ml = world.study("ML");
    let by_words = world.index(ml, "palavra procurada")?;
    let by_both = world.index(ml, "palavra")?;
    let by_meaning = world.index(ml, "sinônimo")?;
    let model = Model {
        name: ModelName("m".to_owned()),
        dimensions: 2,
    };
    world.brain.register_model(&model)?;
    let vectors = [(by_meaning.clone(), vec![1.0, 0.0]), (by_both.clone(), vec![1.0, 0.1])];
    world.brain.store_vectors(ml, &model.name, &vectors)?;
    let query = QueryVector {
        model: &model.name,
        values: &[1.0, 0.0],
    };

    let found = Search::new(&world.brain).run(&world.scope(ml), "palavra procurada", Some(query))?;

    let ids: Vec<_> = found.iter().map(|one| one.chunk.id).collect();
    assert_eq!(ids.first(), Some(&by_both.id));
    assert_eq!(ids.len(), 3);
    assert!(ids.contains(&by_words.id) && ids.contains(&by_meaning.id));
    assert!(found.windows(2).all(|pair| pair[0].score >= pair[1].score));
    Ok(())
}

#[test]
fn only_ten_results_come_back_and_an_empty_question_brings_none() -> Result<(), IndexError> {
    let world = world();
    let ml = world.study("ML");
    for _ in 0..15 {
        world.index(ml, "repetido")?;
    }
    let search = Search::new(&world.brain);

    assert_eq!(search.run(&world.scope(ml), "repetido", None)?.len(), RESULTS);
    assert_eq!(search.run(&world.scope(ml), " \"*\" ", None)?, []);
    Ok(())
}
