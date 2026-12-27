use std::collections::HashSet;

use brain::{Chunk, ChunkIndex, EmbedError, Embedder, IndexError, Model};
use kernel::{ChunkId, IdGenerator, Sha256, SourceRef, SpaceId};

use crate::excerpt::digest;
use crate::{Brain, BrainError, CancelToken, Library};

pub const EMBED_BATCH: usize = 16;

// The excerpts the brain keeps are the ones the Sync sends to the provider.
pub struct BrainIndex<'a> {
    pub index: &'a dyn ChunkIndex,
    pub library: Library<'a>,
    pub ids: &'a dyn IdGenerator,
}

// Tells whether what a note holds now is what was written from it.
pub fn note_fingerprint(title: &str, body: &str) -> Sha256 {
    digest(&format!("{title}\n{body}"))
}

fn failed(error: impl ToString) -> BrainError {
    BrainError(error.to_string())
}

impl Brain for BrainIndex<'_> {
    fn record(&self, space: SpaceId, sources: &[SourceRef]) -> Result<(), BrainError> {
        let materials = self.library.materials(space).map_err(failed)?;
        for source in sources {
            let material = materials.iter().find(|material| &material.source == source);
            let chunks: Vec<Chunk> = material.map_or_else(Vec::new, |material| {
                let split = material.split(&HashSet::new());
                let chunks = split.chunks.into_iter().map(|chunk| Chunk {
                    id: ChunkId::from(self.ids.next_id()),
                    space,
                    source: source.clone(),
                    hash: chunk.hash,
                    title: material.title.clone(),
                    headings: chunk.headings,
                    body: chunk.body,
                });
                chunks.collect()
            });
            self.index.replace(space, source, &chunks).map_err(failed)?;
        }
        Ok(())
    }

    fn retire(&self, space: SpaceId, sources: &[SourceRef]) -> Result<(), BrainError> {
        for source in sources {
            self.index.remove(space, source).map_err(failed)?;
        }
        Ok(())
    }

    fn held(&self, space: SpaceId) -> Result<Vec<SourceRef>, BrainError> {
        self.index.sources(space).map_err(failed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndexingError {
    #[error(transparent)]
    Index(#[from] IndexError),
    #[error(transparent)]
    Embed(#[from] EmbedError),
}

fn text(chunk: &Chunk) -> String {
    let headings = chunk.headings.join(" > ");
    let parts = [chunk.title.as_str(), &headings, &chunk.body];
    let filled: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    filled.join("\n")
}

// Computes what is missing for the installed model and only then makes it the one in use, so an interrupted run
// leaves the previous model answering. `spaces` are all that may hold excerpts.
pub fn embed_pending(
    index: &dyn ChunkIndex,
    embedder: &dyn Embedder,
    spaces: &[SpaceId],
    cancel: &CancelToken,
    observe: &mut dyn FnMut(usize),
) -> Result<(), IndexingError> {
    let done = match embedder.installed() {
        Some(model) => embed_all(index, embedder, &model, spaces, cancel, observe),
        None => Ok(()),
    };
    embedder.release();
    done
}

fn embed_all(
    index: &dyn ChunkIndex,
    embedder: &dyn Embedder,
    model: &Model,
    spaces: &[SpaceId],
    cancel: &CancelToken,
    observe: &mut dyn FnMut(usize),
) -> Result<(), IndexingError> {
    // The model can be removed, or another installed, while this runs.
    let going = || !cancel.is_cancelled() && embedder.installed().as_ref() == Some(model);
    index.register_model(model)?;
    let mut embedded = 0;
    for &space in spaces {
        loop {
            if !going() {
                return Ok(());
            }
            let missing = index.missing_vectors(space, &model.name, EMBED_BATCH)?;
            if missing.is_empty() {
                break;
            }
            let texts: Vec<String> = missing.iter().map(text).collect();
            let vectors = match embedder.embed(model, &texts) {
                Err(EmbedError::Missing) => return Ok(()),
                vectors => vectors?,
            };
            if vectors.len() != missing.len() {
                return Err(EmbedError::Failed("número de vetores inesperado".to_owned()).into());
            }
            let vectors: Vec<_> = missing.into_iter().zip(vectors).collect();
            index.store_vectors(space, &model.name, &vectors)?;
            embedded += vectors.len();
            observe(embedded);
        }
    }
    if going() && index.active_model()?.as_ref() != Some(model) {
        match index.activate_model(&model.name) {
            // Something was synced meanwhile: the next run finishes the change.
            Err(IndexError::Incomplete { .. }) => {}
            activated => activated?,
        }
    }
    if index.active_model()?.as_ref() == Some(model) {
        embedder.retire(model);
    }
    Ok(())
}
