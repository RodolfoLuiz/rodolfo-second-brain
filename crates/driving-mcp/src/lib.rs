mod input;
mod refusal;
mod scope;
mod server;
mod tools;

use std::path::PathBuf;

use brain::{ChunkIndex, Embedder};
use cards::Proposals;
use classes::Classes;
use kernel::{NoteId, SpaceId};
use notes::Notes;
use reading::Reading;
use spaces::Spaces;
use sync::TaskEnvelope;

pub use scope::{NoRepositoryScope, RepositoryScope};
pub use server::{Server, serve};

// No use case here can approve a draft or create a card.
#[derive(Clone, Copy)]
pub struct Session<'a> {
    pub spaces: Spaces<'a>,
    pub notes: Notes<'a>,
    pub proposals: Proposals<'a>,
    pub classes: Classes<'a>,
    pub reading: Reading<'a>,
    pub index: &'a dyn ChunkIndex,
    // Loads the model on the first use, and only then.
    pub embedder: &'a dyn Embedder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    Missing,
    Older,
    Newer,
    Restoring,
    Failed,
}

pub trait Sessions: Send + Sync + 'static {
    fn with(&self, run: &mut dyn FnMut(Session<'_>)) -> Result<(), Unavailable>;
}

pub trait Journal: Send + Sync + 'static {
    fn record(&self, tool: &'static str, space: Option<SpaceId>, note: Option<NoteId>, outcome: &'static str);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Full,
    Cards,
}

#[derive(Debug, Clone)]
pub struct Task {
    pub envelope: TaskEnvelope,
    pub receipt: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub spaces: Vec<String>,
    pub profile: Profile,
    pub task: Option<Task>,
}
