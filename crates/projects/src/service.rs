use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kernel::{Clock, IdGenerator, NoteId, RepoId, Sha256, SpaceId};
use time::OffsetDateTime;

use crate::{
    BrainState, Category, Column, Entry, Health, Lookup, Placement, ProjectNotes, ProjectRepository,
    ProjectRepositoryError, ProjectSpaces, ProjectState, Recorded, RepoLink, RepoLocator, Repository,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProjectError {
    #[error("projeto não encontrado")]
    NotFound,
    #[error("o espaço não é um projeto")]
    NotAProject,
    #[error("o projeto está arquivado; reative-o para continuar")]
    Archived,
    #[error("nota não encontrada neste projeto")]
    NoteNotFound,
    #[error("informe a pasta, o endereço remoto ou os dois")]
    EmptyLink,
    #[error("informe o caminho completo da pasta")]
    RelativeFolder,
    #[error("endereço remoto inválido")]
    InvalidRemote,
    #[error("o endereço remoto não pode conter senha nem token")]
    CredentialInRemote,
    #[error("esse repositório já está ligado ao projeto")]
    AlreadyLinked,
    #[error("ligação não encontrada")]
    LinkNotFound,
    #[error("{0}")]
    Lookup(#[from] Lookup),
    #[error("{0}")]
    Repository(#[from] ProjectRepositoryError),
}

#[derive(Clone, Copy)]
pub struct Ports<'a> {
    pub repository: &'a dyn ProjectRepository,
    pub spaces: &'a dyn ProjectSpaces,
    pub notes: &'a dyn ProjectNotes,
    pub locator: &'a dyn RepoLocator,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Projects<'a> {
    ports: Ports<'a>,
}

impl<'a> Projects<'a> {
    pub fn new(ports: Ports<'a>) -> Self {
        Self { ports }
    }

    pub fn board(&self, space: SpaceId) -> Result<Vec<Column>, ProjectError> {
        self.readable(space)?;
        let placements = self.placements(space)?;
        let mut columns: Vec<Column> = Category::ALL
            .into_iter()
            .map(|category| Column {
                category,
                entries: Vec::new(),
            })
            .collect();
        for note in self.ports.notes.live(space)? {
            let placement = placements.get(&note);
            let category = placement.map(|placement| placement.category).unwrap_or_default();
            if let Some(column) = columns.iter_mut().find(|column| column.category == category) {
                column.entries.push(Entry {
                    note,
                    done_at: placement.and_then(|placement| placement.done_at),
                });
            }
        }
        Ok(columns)
    }

    pub fn move_to(&self, space: SpaceId, note: NoteId, category: Category) -> Result<Placement, ProjectError> {
        self.writable(space)?;
        let mut placement = self.live_placements(space, [note])?[0];
        if placement.category != category {
            placement.category = category;
            placement.done_at = (category == Category::Done).then(|| self.now());
            self.ports.repository.save_placements(&[placement])?;
        }
        Ok(placement)
    }

    // `current` is what each note holds now; whatever was recorded for a note that left is reported too.
    pub fn brain_states(
        &self,
        space: SpaceId,
        current: &[(NoteId, Sha256)],
    ) -> Result<Vec<(NoteId, BrainState)>, ProjectError> {
        self.readable(space)?;
        let placements = self.placements(space)?;
        let live = self.ports.notes.live(space)?;
        let mut states: Vec<(NoteId, BrainState)> = current
            .iter()
            .filter(|(note, _)| live.contains(note))
            .map(|&(note, fingerprint)| {
                let recorded = placements.get(&note).and_then(|placement| placement.recorded);
                let state = match recorded {
                    None => BrainState::NotRecorded,
                    Some(recorded) if recorded.fingerprint == fingerprint => BrainState::UpToDate,
                    Some(_) => BrainState::Changed,
                };
                (note, state)
            })
            .collect();
        let gone = placements
            .values()
            .filter(|placement| placement.recorded.is_some() && !live.contains(&placement.note));
        states.extend(gone.map(|placement| (placement.note, BrainState::Removed)));
        Ok(states)
    }

    // Called after the brain holds the content the fingerprints describe.
    pub fn record(&self, space: SpaceId, written: &[(NoteId, Sha256)]) -> Result<(), ProjectError> {
        self.writable(space)?;
        let mut placements = self.live_placements(space, written.iter().map(|(note, _)| *note))?;
        let at = self.now();
        for (placement, &(_, fingerprint)) in placements.iter_mut().zip(written) {
            placement.recorded = Some(Recorded { fingerprint, at });
        }
        Ok(self.ports.repository.save_placements(&placements)?)
    }

    pub fn forget_recorded(&self, space: SpaceId, note: NoteId) -> Result<(), ProjectError> {
        self.writable(space)?;
        let placement = self.placements(space)?.remove(&note);
        let mut placement = placement.ok_or(ProjectError::NoteNotFound)?;
        placement.recorded = None;
        Ok(self.ports.repository.save_placements(&[placement])?)
    }

    pub fn link(&self, space: SpaceId, folder: Option<&Path>, remote: Option<&str>) -> Result<RepoLink, ProjectError> {
        self.writable(space)?;
        let folder = folder.filter(|folder| !folder.as_os_str().is_empty());
        let remote = remote.map(str::trim).filter(|remote| !remote.is_empty());
        if folder.is_none() && remote.is_none() {
            return Err(ProjectError::EmptyLink);
        }
        if folder.is_some_and(|folder| !folder.is_absolute()) {
            return Err(ProjectError::RelativeFolder);
        }
        remote.map(check_remote).transpose()?;
        let same = |one: &Path, other: &Path| {
            let form = |path: &Path| self.ports.locator.canonical(path).unwrap_or_else(|| path.to_owned());
            form(one) == form(other)
        };
        let repeated = self.ports.repository.repos(space)?.iter().any(|held| match folder {
            Some(folder) => held.folder.as_deref().is_some_and(|kept| same(kept, folder)),
            None => held.remote.as_deref() == remote,
        });
        if repeated {
            return Err(ProjectError::AlreadyLinked);
        }
        let link = RepoLink {
            id: RepoId::from(self.ports.ids.next_id()),
            space,
            folder: folder.map(Path::to_owned),
            remote: remote.map(str::to_owned),
        };
        self.ports.repository.insert_repo(&link)?;
        Ok(link)
    }

    pub fn unlink(&self, space: SpaceId, link: RepoId) -> Result<(), ProjectError> {
        self.writable(space)?;
        let held = self.ports.repository.repo(link)?;
        held.filter(|held| held.space == space)
            .ok_or(ProjectError::LinkNotFound)?;
        Ok(self.ports.repository.delete_repo(link)?)
    }

    pub fn repositories(&self, space: SpaceId) -> Result<Vec<Repository>, ProjectError> {
        self.readable(space)?;
        let links = self.ports.repository.repos(space)?;
        Ok(links
            .into_iter()
            .map(|link| {
                let health = match &link.folder {
                    None => Health::RemoteOnly,
                    Some(folder) if self.ports.locator.exists(folder) => Health::Available,
                    Some(_) => Health::Broken,
                };
                Repository { link, health }
            })
            .collect())
    }

    // The active projects that a program started in `folder` belongs to.
    pub fn projects_at(&self, folder: &Path) -> Result<Vec<SpaceId>, ProjectError> {
        let locator = self.ports.locator;
        let here = locator.locate(folder);
        let inside = locator.canonical(folder);
        let mut found = BTreeSet::new();
        for link in self.ports.repository.all_repos()? {
            let Some(linked) = &link.folder else { continue };
            let matches = match (locator.locate(linked), &here) {
                (Some(linked), Some(here)) => linked.common == here.common,
                // A plain folder covers what is inside it, but not a repository nested there.
                (None, None) => {
                    let linked = locator.canonical(linked);
                    matches!((&inside, linked), (Some(inside), Some(linked)) if inside.starts_with(&linked))
                }
                _ => false,
            };
            if matches && self.ports.spaces.state(link.space)? == ProjectState::Active {
                found.insert(link.space);
            }
        }
        Ok(found.into_iter().collect())
    }

    fn readable(&self, space: SpaceId) -> Result<ProjectState, ProjectError> {
        match self.ports.spaces.state(space)? {
            ProjectState::Missing => Err(ProjectError::NotFound),
            ProjectState::NotProject => Err(ProjectError::NotAProject),
            state => Ok(state),
        }
    }

    fn writable(&self, space: SpaceId) -> Result<(), ProjectError> {
        match self.readable(space)? {
            ProjectState::Archived => Err(ProjectError::Archived),
            _ => Ok(()),
        }
    }

    fn placements(&self, space: SpaceId) -> Result<BTreeMap<NoteId, Placement>, ProjectError> {
        let found = self.ports.repository.placements(space)?;
        Ok(found.into_iter().map(|placement| (placement.note, placement)).collect())
    }

    fn live_placements(
        &self,
        space: SpaceId,
        notes: impl IntoIterator<Item = NoteId>,
    ) -> Result<Vec<Placement>, ProjectError> {
        let live = self.ports.notes.live(space)?;
        let mut placements = self.placements(space)?;
        notes
            .into_iter()
            .map(|note| {
                if !live.contains(&note) {
                    return Err(ProjectError::NoteNotFound);
                }
                Ok(placements.remove(&note).unwrap_or_else(|| Placement::new(space, note)))
            })
            .collect()
    }

    // Repositories keep whole milliseconds.
    fn now(&self) -> OffsetDateTime {
        let now = self.ports.clock.now_utc();
        now.replace_nanosecond(now.nanosecond() / 1_000_000 * 1_000_000)
            .unwrap_or(now)
    }
}

// Remotes are kept to be shown and matched, never to hold a way in.
fn check_remote(remote: &str) -> Result<(), ProjectError> {
    if remote.chars().any(|c| c.is_whitespace() || c.is_control()) || !remote.contains(':') {
        return Err(ProjectError::InvalidRemote);
    }
    let (scheme, rest) = remote.split_once("://").unwrap_or(("", remote));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if let Some((user, _)) = authority.rsplit_once('@') {
        let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
        if web || user.contains(':') {
            return Err(ProjectError::CredentialInRemote);
        }
    }
    if !scheme.is_empty() && rest.contains(['?', '#']) {
        return Err(ProjectError::InvalidRemote);
    }
    Ok(())
}
