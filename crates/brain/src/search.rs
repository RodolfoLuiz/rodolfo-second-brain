use kernel::ChunkId;
use spaces::SearchScope;

use crate::{Chunk, ChunkIndex, IndexError, ModelName, fuse, terms};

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
