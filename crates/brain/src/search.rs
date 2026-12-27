use kernel::ChunkId;
use spaces::SearchScope;

use crate::{Chunk, ChunkIndex, EmbedError, Embedder, IndexError, ModelName, fuse, terms};

pub const CANDIDATES: usize = 50;
pub const RESULTS: usize = 10;

#[derive(Debug, Clone, Copy)]
pub struct QueryVector<'a> {
    pub model: &'a ModelName,
    pub values: &'a [f32],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub chunk: Chunk,
    pub score: f64,
}

#[derive(Clone, Copy)]
pub struct Search<'a> {
    index: &'a dyn ChunkIndex,
}

impl<'a> Search<'a> {
    pub fn new(index: &'a dyn ChunkIndex) -> Self {
        Self { index }
    }

    pub fn run(
        &self,
        scope: &SearchScope,
        question: &str,
        vector: Option<QueryVector<'_>>,
    ) -> Result<Vec<Found>, IndexError> {
        if terms(question).is_empty() {
            return Ok(Vec::new());
        }
        let mut lists = self.index.search_text(scope, question, CANDIDATES)?;
        if let Some(query) = vector {
            lists.extend(
                self.index
                    .search_vectors(scope, query.model, query.values, CANDIDATES)?,
            );
        }
        let rankings: Vec<Vec<ChunkId>> = lists
            .iter()
            .map(|list| list.hits.iter().map(|hit| hit.chunk).collect())
            .collect();
        let mut fused = fuse(&rankings);
        fused.truncate(RESULTS);
        let ids: Vec<ChunkId> = fused.iter().map(|one| one.item).collect();
        let chunks = self.index.chunks(scope, &ids)?;
        Ok(chunks
            .into_iter()
            .filter_map(|chunk| {
                let score = fused.iter().find(|one| one.item == chunk.id)?.score;
                Some(Found { chunk, score })
            })
            .collect())
    }
}

// Why a search could not also go by meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Without {
    Model,
    Index,
    // The files of the model the index was built with are gone, and the new one has not finished.
    PreviousModel,
    Failure,
}

// The one way a question is searched by meaning, for every front of the app, so that they agree on the order.
// `words` is what is searched by words; the whole question is what gets a vector.
pub fn by_meaning(
    index: &dyn ChunkIndex,
    embedder: &dyn Embedder,
    scope: &SearchScope,
    question: &str,
    words: &str,
) -> Result<Result<Vec<Found>, Without>, IndexError> {
    let Some(mut model) = index.active_model()? else {
        return Ok(Err(embedder.installed().map_or(Without::Model, |_| Without::Index)));
    };
    loop {
        let vectors = match embedder.embed(&model, &[question.to_owned()]) {
            Ok(vectors) => vectors,
            Err(EmbedError::Missing) => {
                // The index may have moved to the new model since it was read.
                if let Some(changed) = index.active_model()?.filter(|now| *now != model) {
                    model = changed;
                    continue;
                }
                let other = embedder.installed().is_some_and(|installed| installed != model);
                return Ok(Err(if other { Without::PreviousModel } else { Without::Model }));
            }
            Err(_) => return Ok(Err(Without::Failure)),
        };
        let Some(values) = vectors.first() else {
            return Ok(Err(Without::Failure));
        };
        let vector = QueryVector {
            model: &model.name,
            values,
        };
        return match Search::new(index).run(scope, words, Some(vector)) {
            Err(IndexError::InvalidVector) => Ok(Err(Without::Failure)),
            found => found.map(Ok),
        };
    }
}
