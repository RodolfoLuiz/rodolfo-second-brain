#![cfg(test)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use adapter_sqlite::Database;
use kernel::{IdGenerator, NoteId, RepoId, Sha256, SpaceId};
use projects::{Category, Placement, ProjectRepository, ProjectRepositoryError, Recorded, RepoLink};
use rusqlite::Connection;
use tempfile::TempDir;
use testkit::{SequentialIds, contract};
use time::macros::datetime;

struct World {
    database: Database,
    raw: Connection,
    ids: SequentialIds,
    dir: TempDir,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&dir.path().join("brain.db")).expect("open");
        let raw = Connection::open(dir.path().join("brain.db")).expect("raw");
        raw.pragma_update(None, "foreign_keys", true).expect("pragma");
        Self {
            dir,
            database,
            raw,
            ids: SequentialIds::default(),
        }
    }

    fn space(&self, kind: &str) -> SpaceId {
        let id = SpaceId::from(self.ids.next_id());
        let sql = format!("INSERT INTO space VALUES ('{id}', '{kind}', '{id}', '{id}', 0)");
        self.raw.execute_batch(&sql).expect("space");
        id
    }

    fn note(&self, space: SpaceId) -> NoteId {
        let id = NoteId::from(self.ids.next_id());
        let sql = format!("INSERT INTO note VALUES ('{id}', '{space}', 't', 't', '', 'user', 0, 1, 1, NULL, 1)");
        self.raw.execute_batch(&sql).expect("note");
        id
    }

    fn link(&self, space: SpaceId, folder: PathBuf) -> RepoLink {
        RepoLink {
            id: RepoId::from(self.ids.next_id()),
            space,
            folder: Some(folder),
            remote: None,
        }
    }
}

#[test]
fn o_adaptador_cumpre_o_contrato() {
    let world = World::new();
    let spaces = [world.space("project"), world.space("project")];
    let notes = [world.note(spaces[0]), world.note(spaces[0]), world.note(spaces[1])];
    contract::projects::run(&world.database.projects(), spaces, notes, &world.ids);
}

#[test]
fn so_um_projeto_tem_tipos_de_nota_e_repositorios() {
    let world = World::new();
    let study = world.space("study");
    let note = world.note(study);
    let repository = world.database.projects();

    let placed = repository.save_placements(&[Placement::new(study, note)]);
    let linked = repository.insert_repo(&world.link(study, PathBuf::from("C:\\exemplo")));

    assert!(matches!(placed, Err(ProjectRepositoryError::Storage(_))), "{placed:?}");
    assert!(matches!(linked, Err(ProjectRepositoryError::Storage(_))), "{linked:?}");
    assert_eq!(repository.placements(study), Ok(Vec::new()));
    assert_eq!(repository.repos(study), Ok(Vec::new()));
}

#[test]
fn um_lote_com_uma_nota_invalida_nao_grava_nada() {
    let world = World::new();
    let project = world.space("project");
    let other = world.space("project");
    let (mine, foreign) = (world.note(project), world.note(other));
    let repository = world.database.projects();

    let batch = [Placement::new(project, mine), Placement::new(project, foreign)];

    assert!(repository.save_placements(&batch).is_err());
    assert_eq!(repository.placement(mine), Ok(None));
}

#[test]
fn a_lixeira_guarda_o_registro_e_a_exclusao_definitiva_o_leva() {
    let world = World::new();
    let project = world.space("project");
    let note = world.note(project);
    let repository = world.database.projects();
    let placement = Placement {
        category: Category::Done,
        done_at: Some(datetime!(2026-03-10 12:00 UTC)),
        recorded: Some(Recorded {
            fingerprint: Sha256::from_bytes([9; 32]),
            at: datetime!(2026-03-11 12:00 UTC),
        }),
        ..Placement::new(project, note)
    };
    repository.save_placements(&[placement]).expect("save");
    world.raw.execute("UPDATE note SET deleted_at = 5", []).expect("trash");
    assert_eq!(repository.placement(note), Ok(Some(placement)));
    world.raw.execute("DELETE FROM note", []).expect("purge");
    assert_eq!(repository.placement(note), Ok(None));
}

#[test]
fn pastas_com_acento_e_espaco_voltam_iguais_e_as_sem_texto_sao_recusadas() {
    let world = World::new();
    let project = world.space("project");
    let repository = world.database.projects();
    let accented = world.link(project, PathBuf::from("C:\\Usuários\\Anotações de aula\\código 2"));
    repository.insert_repo(&accented).expect("accented");
    let reopened = Database::open(&world.dir.path().join("brain.db")).expect("reopen");
    assert_eq!(reopened.projects().repo(accented.id), Ok(Some(accented)));

    let unpaired = OsString::from_wide(&[u16::from(b'C'), u16::from(b':'), u16::from(b'\\'), 0xD800]);
    let refused = repository.insert_repo(&world.link(project, PathBuf::from(unpaired)));

    assert!(
        matches!(refused, Err(ProjectRepositoryError::Storage(_))),
        "{refused:?}"
    );
    assert_eq!(repository.repos(project).map(|links| links.len()), Ok(1));
}
