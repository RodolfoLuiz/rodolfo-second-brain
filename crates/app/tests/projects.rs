#![cfg(test)]

#[path = "../../adapter-system/tests/support/mod.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use adapter_sqlite::Database;
use adapter_system::{DataRoot, FolderRepos, FsBlobStore, UuidV7Generator};
use app::{SpacesReach, open_data};
use kernel::{Clock, IdGenerator, NoteId, SpaceId};
use notes::{NoteDraft, Notes, Ports as NotePorts};
use projects::{
    Category, Health, Location, Lookup, Ports, ProjectNotes, ProjectSpaces, ProjectState, Projects, RepoLocator,
};
use spaces::{SpaceKind, Spaces};
use testkit::{FakeClock, InMemoryProjects, SequentialIds};
use time::macros::{datetime, offset};

struct Active;

impl ProjectSpaces for Active {
    fn state(&self, _space: SpaceId) -> Result<ProjectState, Lookup> {
        Ok(ProjectState::Active)
    }
}

struct NoFolders;

impl RepoLocator for NoFolders {
    fn exists(&self, _folder: &Path) -> bool {
        false
    }

    fn canonical(&self, _folder: &Path) -> Option<PathBuf> {
        None
    }

    fn locate(&self, _folder: &Path) -> Option<Location> {
        None
    }
}

struct Live(Database);

impl ProjectNotes for Live {
    fn live(&self, space: SpaceId) -> Result<Vec<NoteId>, Lookup> {
        let repository = self.0.notes();
        let notes = notes::NoteRepository::in_space(&repository, space).map_err(|_| Lookup::Notes)?;
        Ok(notes
            .iter()
            .filter(|note| !note.is_trashed())
            .map(|note| note.id)
            .collect())
    }
}

#[test]
fn concluir_um_item() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = DataRoot::new(dir.path().to_owned());
    let database = open_data(&data).expect("data");
    let clock = Arc::new(FakeClock::new(datetime!(2026-03-10 12:00 UTC), offset!(-3)));
    let ids = UuidV7Generator::new(clock.clone() as Arc<dyn Clock>);
    let spaces = database.spaces();
    let spaces = Spaces::new(&spaces, &ids);
    let project = spaces.create(SpaceKind::Project, "brain").expect("project").id;
    let (repository, reach, blobs) = (database.notes(), SpacesReach(spaces), FsBlobStore::new(data.blobs()));
    let notes = Notes::new(NotePorts {
        repository: &repository,
        reach: &reach,
        blobs: &blobs,
        clock: clock.as_ref(),
        ids: &ids,
    });
    let draft = NoteDraft {
        title: "Escrever o leitor",
        body: "Paginação e [[marcações]].",
        tags: &["leitor"],
    };
    let note = notes.create(project, draft).expect("note");
    let (items, live) = (InMemoryProjects::default(), Live(database.clone()));
    let projects = Projects::new(Ports {
        repository: &items,
        spaces: &Active,
        notes: &live,
        locator: &NoFolders,
        clock: clock.as_ref(),
        ids: &ids,
    });
    projects.move_to(project, note.id, Category::Todo).expect("todo");
    clock.advance(time::Duration::days(3));

    projects.move_to(project, note.id, Category::Done).expect("done");

    let board = projects.board(project).expect("board");
    let done = board
        .iter()
        .find(|column| column.category == Category::Done)
        .expect("done");
    assert_eq!(done.entries.len(), 1);
    assert_eq!(done.entries[0].note, note.id);
    assert_eq!(done.entries[0].done_at, Some(datetime!(2026-03-13 12:00 UTC)));
    assert!(
        board
            .iter()
            .filter(|column| column.category != Category::Done)
            .all(|column| column.entries.is_empty())
    );
    assert_eq!(notes.open(note.id).expect("content"), note);
}

struct NoNotes;

impl ProjectNotes for NoNotes {
    fn live(&self, _space: SpaceId) -> Result<Vec<NoteId>, Lookup> {
        Ok(Vec::new())
    }
}

#[test]
fn ligar_um_repositorio() {
    let repos = support::repositories();
    let before = support::tree(repos.root.path());
    let (items, ids) = (InMemoryProjects::default(), SequentialIds::default());
    let clock = FakeClock::new(datetime!(2026-03-10 12:00 UTC), offset!(-3));
    let projects = Projects::new(Ports {
        repository: &items,
        spaces: &Active,
        notes: &NoNotes,
        locator: &FolderRepos,
        clock: &clock,
        ids: &ids,
    });
    let project = SpaceId::from(ids.next_id());

    let remote = Some("https://example.org/principal.git");
    projects.link(project, Some(&repos.main), remote).expect("link");
    projects.link(project, Some(&repos.separate), None).expect("second");

    let listed = projects.repositories(project).expect("listed");
    assert!(listed.iter().all(|one| one.health == Health::Available));
    for inside in [
        &repos.main,
        &repos.worktree,
        &repos.worktree.join("src"),
        &repos.separate,
    ] {
        assert_eq!(
            projects.projects_at(inside).expect("found"),
            [project],
            "{}",
            inside.display()
        );
    }
    assert_eq!(projects.projects_at(&repos.submodule).expect("found"), []);
    assert_eq!(
        support::tree(repos.root.path()),
        before,
        "nothing was created or changed"
    );
}
