use kernel::{ChunkId, Sha256, SourceRef, SpaceId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub id: ChunkId,
    pub space: SpaceId,
    pub source: SourceRef,
    pub hash: Sha256,
    pub title: String,
    pub headings: Vec<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModelName(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub name: ModelName,
    pub dimensions: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub chunk: ChunkId,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpaceHits {
    pub space: SpaceId,
    pub hits: Vec<Hit>,
}
