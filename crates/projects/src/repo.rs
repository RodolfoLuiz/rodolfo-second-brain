use std::path::PathBuf;

use kernel::{RepoId, SpaceId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoLink {
    pub id: RepoId,
    pub space: SpaceId,
    pub folder: Option<PathBuf>,
    pub remote: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Available,
    Broken,
    RemoteOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub link: RepoLink,
    pub health: Health,
}

// Worktrees of one repository differ in `root` and share `common`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub root: PathBuf,
    pub common: PathBuf,
}
