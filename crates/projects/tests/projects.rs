#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use kernel::{IdGenerator, NoteId, Sha256, SpaceId};
use projects::{
    BrainState, Category, Health, Location, Lookup, Ports, ProjectError, ProjectNotes, ProjectSpaces, ProjectState,
    Projects, RepoLocator,
};
use testkit::{FakeClock, InMemoryProjects, SequentialIds, contract};
use time::macros::{datetime, offset};

#[derive(Default)]
struct Spaces(Mutex<BTreeMap<SpaceId, ProjectState>>);

impl ProjectSpaces for Spaces {
    fn state(&self, space: SpaceId) -> Result<ProjectState, Lookup> {
        let states = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(states.get(&space).copied().unwrap_or(ProjectState::Missing))
    }
}

#[derive(Default)]
struct Live(Mutex<BTreeMap<SpaceId, Vec<NoteId>>>);

impl ProjectNotes for Live {
    fn live(&self, space: SpaceId) -> Result<Vec<NoteId>, Lookup> {
        let notes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(notes.get(&space).cloned().unwrap_or_default())
    }
}

// Folders are names; a root ends at a `repo*` component and `-wt` roots share its repository.
#[derive(Default)]
struct Folders(Mutex<BTreeSet<PathBuf>>);

impl RepoLocator for Folders {
    fn exists(&self, folder: &Path) -> bool {
        let folders = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        self.canonical(folder).is_some_and(|folder| folders.contains(&folder))
    }

    fn canonical(&self, folder: &Path) -> Option<PathBuf> {
        Some(PathBuf::from(folder.to_string_lossy().to_lowercase()))
    }

    fn locate(&self, folder: &Path) -> Option<Location> {
        let folder = self.canonical(folder)?;
        let root = folder.ancestors().find(|one| {
            let name = one.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("repo")
        })?;
        let name = root.file_name().unwrap_or_default().to_string_lossy();
        let common = name.trim_end_matches("-wt").to_owned();
        Some(Location {
            root: root.to_owned(),
            common: PathBuf::from(common),
        })
    }
}

struct World {
    repository: InMemoryProjects,
    spaces: Spaces,
    notes: Live,
    folders: Folders,
    clock: FakeClock,
    ids: SequentialIds,
}

impl World {
    fn new() -> Self {
        Self {
            repository: InMemoryProjects::default(),
            spaces: Spaces::default(),
            notes: Live::default(),
            folders: Folders::default(),
            clock: FakeClock::new(datetime!(2026-03-10 12:00:00.123456 UTC), offset!(-3)),
            ids: SequentialIds::default(),
        }
    }

    fn projects(&self) -> Projects<'_> {
        Projects::new(Ports {
            repository: &self.repository,
            spaces: &self.spaces,
            notes: &self.notes,
            locator: &self.folders,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    fn space(&self, state: ProjectState) -> SpaceId {
        let id = SpaceId::from(self.ids.next_id());
        self.set(id, state);
        id
    }

    fn set(&self, space: SpaceId, state: ProjectState) {
        self.spaces.0.lock().expect("spaces").insert(space, state);
    }

    fn project(&self) -> SpaceId {
        self.space(ProjectState::Active)
    }

    fn note(&self, space: SpaceId) -> NoteId {
        let id = NoteId::from(self.ids.next_id());
        self.notes.0.lock().expect("notes").entry(space).or_default().push(id);
        id
    }

    fn trash(&self, space: SpaceId, note: NoteId) {
        let mut notes = self.notes.0.lock().expect("notes");
        notes.entry(space).or_default().retain(|one| *one != note);
    }

    fn folder(&self, path: &str) -> PathBuf {
        let path = PathBuf::from(path);
        let kept = self.folders.canonical(&path).expect("canonical");
        self.folders.0.lock().expect("folders").insert(kept);
        path
    }

    fn column(&self, space: SpaceId, category: Category) -> Vec<NoteId> {
        let board = self.projects().board(space).expect("board");
        let column = board.into_iter().find(|column| column.category == category);
        let entries = column.expect("column").entries;
        entries.into_iter().map(|entry| entry.note).collect()
    }
}

fn hash(byte: u8) -> Sha256 {
    Sha256::from_bytes([byte; 32])
}

#[test]
fn o_quadro_tem_os_cinco_tipos_e_a_nota_nova_fica_em_geral() {
    let world = World::new();
    let project = world.project();
    let note = world.note(project);

    let board = world.projects().board(project).expect("board");

    let names: Vec<&str> = board.iter().map(|column| column.category.name()).collect();
    assert_eq!(names, ["A fazer", "Feito", "Arquitetura", "Pendências", "Geral"]);
    assert_eq!(world.column(project, Category::General), [note]);
}

#[test]
fn a_data_de_conclusao_vale_enquanto_a_nota_esta_em_feito() {
    let world = World::new();
    let project = world.project();
    let note = world.note(project);
    let projects = world.projects();
    let todo = projects.move_to(project, note, Category::Todo).expect("todo");
    assert_eq!(todo.done_at, None);

    let done = projects.move_to(project, note, Category::Done).expect("done");

    let concluded = datetime!(2026-03-10 12:00:00.123 UTC);
    assert_eq!(done.done_at, Some(concluded));
    let board = projects.board(project).expect("board");
    assert_eq!(board[1].entries[0].done_at, Some(concluded));
    assert_eq!(world.column(project, Category::Todo), []);
    world.clock.advance(time::Duration::days(2));
    let again = projects.move_to(project, note, Category::Done).expect("again");
    assert_eq!(again.done_at, Some(concluded), "moving to where it is changes nothing");
    let reopened = projects.move_to(project, note, Category::Pending).expect("reopened");
    assert_eq!(reopened.done_at, None);
}

#[test]
fn so_notas_vivas_de_um_projeto_ativo_mudam_de_tipo() {
    let world = World::new();
    let projects = world.projects();
    let project = world.project();
    let other = world.project();
    let foreign = world.note(other);
    let trashed = world.note(project);
    world.trash(project, trashed);
    for note in [foreign, trashed] {
        let refused = projects.move_to(project, note, Category::Done);
        assert_eq!(refused, Err(ProjectError::NoteNotFound));
    }
    let study = world.space(ProjectState::NotProject);
    assert_eq!(projects.board(study), Err(ProjectError::NotAProject));
    let missing = SpaceId::from(world.ids.next_id());
    assert_eq!(projects.board(missing), Err(ProjectError::NotFound));
    let note = world.note(project);
    world.set(project, ProjectState::Archived);
    assert_eq!(
        projects.move_to(project, note, Category::Done),
        Err(ProjectError::Archived)
    );
    assert_eq!(
        projects.link(project, None, Some("https://example.org/a.git")),
        Err(ProjectError::Archived)
    );
    assert_eq!(
        projects.record(project, &[(note, hash(1))]),
        Err(ProjectError::Archived)
    );
    assert_eq!(world.column(project, Category::General), [note], "reading still works");
}

#[test]
fn o_estado_no_brain_mostra_o_que_falta_gravar() {
    let world = World::new();
    let project = world.project();
    let [architecture, todo, general] = [(); 3].map(|()| world.note(project));
    let projects = world.projects();
    projects
        .move_to(project, architecture, Category::Architecture)
        .expect("move");
    let current = [(architecture, hash(1)), (todo, hash(2)), (general, hash(3))];
    let states = |current: &[(NoteId, Sha256)]| projects.brain_states(project, current).expect("states");
    assert_eq!(
        states(&current),
        current.map(|(note, _)| (note, BrainState::NotRecorded))
    );

    projects.record(project, &current[..2]).expect("record");

    assert_eq!(
        states(&[(architecture, hash(1)), (todo, hash(9)), (general, hash(3))]),
        [
            (architecture, BrainState::UpToDate),
            (todo, BrainState::Changed),
            (general, BrainState::NotRecorded),
        ]
    );
    assert_eq!(
        world.column(project, Category::Architecture),
        [architecture],
        "recording keeps the type"
    );
    world.trash(project, todo);
    assert_eq!(
        states(&[(architecture, hash(1))]),
        [(architecture, BrainState::UpToDate), (todo, BrainState::Removed)]
    );
    projects.forget_recorded(project, todo).expect("forget");
    assert_eq!(
        states(&[(architecture, hash(1))]),
        [(architecture, BrainState::UpToDate)]
    );
    assert_eq!(
        projects.record(project, &[(todo, hash(2))]),
        Err(ProjectError::NoteNotFound)
    );
}

#[test]
fn um_projeto_tem_varios_repositorios_por_pasta_remoto_ou_ambos() {
    let world = World::new();
    let project = world.project();
    let folder = world.folder("C:\\exemplo\\repo-um");
    let projects = world.projects();

    let local = projects.link(project, Some(&folder), None).expect("local");
    let remote = projects
        .link(project, None, Some("  git@example.org:grupo/dois.git "))
        .expect("remote");

    assert_eq!(remote.remote.as_deref(), Some("git@example.org:grupo/dois.git"));
    let listed = projects.repositories(project).expect("listed");
    let health: Vec<Health> = listed.iter().map(|one| one.health).collect();
    assert_eq!(health, [Health::Available, Health::RemoteOnly]);
    assert_eq!(listed[0].link, local);
    projects.unlink(project, local.id).expect("unlink");
    assert_eq!(projects.repositories(project).expect("listed").len(), 1);
    let other = world.project();
    assert_eq!(projects.unlink(other, remote.id), Err(ProjectError::LinkNotFound));
}

#[test]
fn ligacoes_invalidas_ou_repetidas_sao_recusadas() {
    let world = World::new();
    let project = world.project();
    let folder = world.folder("C:\\exemplo\\repo-um");
    let projects = world.projects();
    let refused = |folder: Option<&Path>, remote: Option<&str>| projects.link(project, folder, remote).err();
    assert_eq!(refused(None, None), Some(ProjectError::EmptyLink));
    assert_eq!(refused(None, Some("   ")), Some(ProjectError::EmptyLink));
    assert_eq!(
        refused(Some(Path::new("relativa\\repo")), None),
        Some(ProjectError::RelativeFolder)
    );
    assert_eq!(refused(None, Some("https://a b")), Some(ProjectError::InvalidRemote));
    for secret in [
        "https://ghp_tokenficticio@example.org/a.git",
        "https://usuario:senha@example.org/a.git",
        "ssh://git:senha@example.org/a.git",
    ] {
        assert_eq!(
            refused(None, Some(secret)),
            Some(ProjectError::CredentialInRemote),
            "{secret}"
        );
    }
    for plain in [
        "ssh://git@example.org/a.git",
        "git@example.org:b.git",
        "https://example.org/@c.git",
    ] {
        assert_eq!(refused(None, Some(plain)), None, "{plain}");
    }
    projects.link(project, Some(&folder), None).expect("first");
    let shouting = PathBuf::from("C:\\EXEMPLO\\repo-um");
    assert_eq!(refused(Some(&shouting), None), Some(ProjectError::AlreadyLinked));
    assert_eq!(
        refused(None, Some("git@example.org:b.git")),
        Some(ProjectError::AlreadyLinked)
    );
}

#[test]
fn a_pasta_que_sumiu_quebra_a_ligacao_sem_tocar_nas_notas() {
    let world = World::new();
    let project = world.project();
    let note = world.note(project);
    let projects = world.projects();
    projects.move_to(project, note, Category::Todo).expect("move");
    let folder = world.folder("C:\\exemplo\\repo-um");
    projects.link(project, Some(&folder), None).expect("link");

    world.folders.0.lock().expect("folders").clear();

    let listed = projects.repositories(project).expect("listed");
    assert_eq!(listed[0].health, Health::Broken);
    assert_eq!(world.column(project, Category::Todo), [note]);
}

#[test]
fn os_projetos_de_uma_pasta_saem_do_repositorio_que_a_contem() {
    let world = World::new();
    let [brain, tools, study_notes, shelved] = [(); 4].map(|()| world.project());
    let main = world.folder("C:\\exemplo\\repo-um");
    let worktree = world.folder("C:\\outra\\repo-um-wt");
    let subfolder = world.folder("C:\\exemplo\\repo-dois\\docs");
    let plain = world.folder("C:\\exemplo\\anotacoes");
    let _ = (worktree, subfolder);
    let projects = world.projects();
    projects.link(brain, Some(&main), None).expect("brain");
    projects
        .link(tools, Some(Path::new("C:\\exemplo\\repo-dois\\docs")), None)
        .expect("tools");
    projects.link(study_notes, Some(&plain), None).expect("plain");
    projects.link(shelved, Some(&main), None).expect("shelved");
    world.set(shelved, ProjectState::Archived);
    let at = |folder: &str| projects.projects_at(Path::new(folder)).expect("projects");

    assert_eq!(at("C:\\exemplo\\repo-um\\crates\\app"), [brain]);
    assert_eq!(
        at("C:\\outra\\repo-um-wt\\crates"),
        [brain],
        "a worktree is the same repository"
    );
    assert_eq!(
        at("C:\\exemplo\\repo-dois"),
        [tools],
        "linking a subfolder links the repository"
    );
    assert_eq!(
        at("C:\\exemplo\\anotacoes\\2026"),
        [study_notes],
        "a plain folder covers what is inside"
    );
    assert_eq!(at("C:\\exemplo"), []);
    assert_eq!(
        at("C:\\exemplo\\anotacoes\\repo-alheio"),
        [],
        "a nested repository is not the folder"
    );
    projects.link(tools, Some(&main), None).expect("shared");
    assert_eq!(at("C:\\exemplo\\repo-um"), [brain, tools]);
}

#[test]
fn o_repositorio_em_memoria_cumpre_o_contrato() {
    let ids = SequentialIds::default();
    let spaces = [(); 2].map(|()| SpaceId::from(ids.next_id()));
    let notes = [(); 3].map(|()| NoteId::from(ids.next_id()));
    contract::projects::run(&InMemoryProjects::default(), spaces, notes, &ids);
}

#[test]
fn so_enderecos_web_podem_ser_abertos() {
    for web in [
        "https://example.org/um.git",
        "HTTP://example.org/um",
        "https://[::1]:8080/um",
    ] {
        assert_eq!(projects::web_address(web), Some(web));
    }
    for shown in [
        "git@example.org:eu/um.git",
        "ssh://git@example.org/um.git",
        "git://example.org/um.git",
        "file:///C:/Windows/System32/calc.exe",
        "javascript:alert(1)",
        "https:um",
        "https://",
        "https:///um",
        "httpsx://example.org",
        "C:\\exemplo\\um.exe",
    ] {
        assert_eq!(projects::web_address(shown), None, "{shown}");
    }
}
