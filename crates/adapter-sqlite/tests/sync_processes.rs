#![cfg(test)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use adapter_sqlite::Database;
use cards::{CardContent, CardDraft, DraftInbox, DraftRecord, DraftRepository, DraftState};
use kernel::{DraftId, IdGenerator, NoteId, Sha256, SourceRef, SpaceId, SyncRunId, UuidV7};
use rusqlite::Connection;
use spaces::{Space, SpaceKind, SpaceName, SpaceRepository};
use sync::{Claim, ExcerptRef, JobState, NewItem, SyncRepository};
use tempfile::TempDir;
use testkit::SequentialIds;
use time::OffsetDateTime;

const CHILD_DATABASE: &str = "BRAIN_TEST_WORKER_DATABASE";
const CHILD_SPACE: &str = "BRAIN_TEST_WORKER_SPACE";
const CHILD_RUN: &str = "BRAIN_TEST_WORKER_RUN";
const CHILD_MARKER: &str = "BRAIN_TEST_WORKER_MARKER";
const LEASE: Duration = Duration::from_secs(600);
const PATIENCE: Duration = Duration::from_secs(60);

struct World {
    path: PathBuf,
    database: Database,
    space: SpaceId,
    run: SyncRunId,
    dir: TempDir,
}

fn world(excerpts: u32) -> World {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let database = Database::open(&path).expect("open");
    let ids = SequentialIds::default();
    let space = Space {
        id: SpaceId::from(ids.next_id()),
        kind: SpaceKind::Study,
        name: SpaceName::new("ML").expect("name"),
        archived: false,
    };
    database.spaces().insert(&space).expect("space");
    let items: Vec<NewItem> = (0..excerpts)
        .map(|n| NewItem {
            item: ids.next_id().into(),
            job: ids.next_id().into(),
            excerpt: ExcerptRef {
                source: SourceRef::note(NoteId::from(ids.next_id())),
                hash: Sha256::from_bytes([n as u8; 32]),
            },
        })
        .collect();
    let run = SyncRunId::from(ids.next_id());
    let queued = database
        .sync_queue()
        .enqueue(space.id, run, &items, OffsetDateTime::now_utc())
        .expect("enqueue");
    assert_eq!(queued, excerpts as usize);
    World {
        path,
        database,
        space: space.id,
        run,
        dir,
    }
}

fn draft(claim: &Claim, n: u64) -> CardDraft {
    let content = CardContent::Basic {
        front: format!("pergunta {n}?"),
        back: "r".to_owned(),
    };
    let now = OffsetDateTime::now_utc();
    CardDraft::restore(DraftRecord {
        id: DraftId::from(UuidV7::from_parts(n, [7; 10])),
        space: claim.space,
        state: DraftState::Proposed,
        proposed: content.clone(),
        content,
        source: claim.excerpt.source.clone(),
        excerpt: Some(claim.excerpt.hash),
        ticket: Some(claim.ticket()),
        card: None,
        created_at: now,
        updated_at: now,
        revision: 1,
    })
}

struct Spawned(Child);

impl Drop for Spawned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl World {
    fn spawn(&self, role: &str, marker: &str) -> Spawned {
        let child = Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", role, "--nocapture", "--test-threads=1"])
            .env(CHILD_DATABASE, &self.path)
            .env(CHILD_SPACE, self.space.to_string())
            .env(CHILD_RUN, self.run.to_string())
            .env(CHILD_MARKER, self.dir.path().join(marker))
            .stdout(Stdio::null())
            .spawn()
            .expect("child");
        Spawned(child)
    }
}

fn as_child() -> Option<(Database, SpaceId, SyncRunId, PathBuf)> {
    let path = std::env::var_os(CHILD_DATABASE)?;
    let database = Database::open_current(Path::new(&path)).expect("open");
    let text = |name| std::env::var(name).expect(name);
    Some((
        database,
        text(CHILD_SPACE).parse().expect("space"),
        text(CHILD_RUN).parse().expect("run"),
        PathBuf::from(text(CHILD_MARKER)),
    ))
}

fn wait_for(path: &Path, child: &mut Spawned) {
    let started = Instant::now();
    while !path.exists() {
        assert!(child.0.try_wait().expect("child").is_none(), "child ended early");
        assert!(started.elapsed() < PATIENCE, "child never got there");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn processo_filho_que_morre_no_meio_da_gravacao() {
    let Some((database, space, run, marker)) = as_child() else {
        return;
    };
    let queue = database.sync_queue();
    let claim = queue
        .claim(space, run, OffsetDateTime::now_utc(), LEASE)
        .expect("claim")
        .expect("task");
    database
        .drafts()
        .add(space, &mut |_| vec![draft(&claim, 1)])
        .expect("staged");
    let _ = queue.complete(&claim, OffsetDateTime::now_utc(), &mut |_| {
        fs::write(&marker, "inserting").expect("marker");
        vec![draft(&claim, 2)]
    });
}

#[test]
fn encerrar_o_processo_no_meio_deixa_a_tarefa_pendente_e_sem_dados_parciais() {
    let world = world(1);
    let raw = Connection::open(&world.path).expect("raw");
    // Holds the child inside the transaction, after the drafts are inserted and before the commit.
    raw.execute_batch(
        "CREATE TRIGGER stall AFTER UPDATE ON job WHEN NEW.state = 'done' BEGIN
             SELECT count(*) FROM (
                 WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 4000000000) SELECT n FROM s
             );
         END;",
    )
    .expect("stall");
    let marker = world.dir.path().join("inserting");
    let mut child = world.spawn("processo_filho_que_morre_no_meio_da_gravacao", "inserting");
    wait_for(&marker, &mut child);
    thread::sleep(Duration::from_millis(500));
    assert!(child.0.try_wait().expect("child").is_none(), "the write finished");

    child.0.kill().expect("kill");
    child.0.wait().expect("wait");
    drop(child);
    raw.execute_batch("DROP TRIGGER stall").expect("release");

    let queue = world.database.sync_queue();
    let drafts = world.database.drafts();
    let task = queue.run(world.space, world.run).expect("run").tasks.remove(0);
    assert_ne!(task.state, JobState::Done);
    assert!(drafts.drafts(world.space).expect("drafts").is_empty());
    assert_eq!(
        drafts.shelf(world.space).expect("shelf").drafts.len(),
        1,
        "only what was staged"
    );
    let sound: String = raw
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("check");
    assert_eq!(sound, "ok");

    assert_eq!(queue.recover(OffsetDateTime::now_utc()).expect("recover"), 1);

    let task = queue.run(world.space, world.run).expect("run").tasks.remove(0);
    assert_eq!((task.state, task.failure, task.attempts), (JobState::Pending, None, 1));
    assert!(drafts.shelf(world.space).expect("shelf").drafts.is_empty());
    let again = queue
        .claim(world.space, world.run, OffsetDateTime::now_utc(), LEASE)
        .expect("claim")
        .expect("pending task");
    queue
        .complete(&again, OffsetDateTime::now_utc(), &mut |_| vec![draft(&again, 3)])
        .expect("complete");
    assert_eq!(drafts.drafts(world.space).expect("drafts").len(), 1);
}

#[test]
fn processo_filho_que_consome_a_fila() {
    let Some((database, space, run, marker)) = as_child() else {
        return;
    };
    let gate = marker.with_file_name("gate");
    fs::write(marker.with_extension("ready"), "").expect("ready");
    while !gate.exists() {
        thread::sleep(Duration::from_millis(1));
    }
    let queue = database.sync_queue();
    let mut taken = String::new();
    while let Some(claim) = queue
        .claim(space, run, OffsetDateTime::now_utc(), LEASE)
        .expect("claim")
    {
        queue
            .complete(&claim, OffsetDateTime::now_utc(), &mut |_| Vec::new())
            .expect("complete");
        taken.push_str(&format!("{}\n", claim.job));
    }
    fs::write(marker, taken).expect("report");
}

#[test]
fn dois_processos_nao_executam_a_mesma_tarefa() {
    let world = world(200);
    let names = ["first", "second"];
    let mut children: Vec<Spawned> = names
        .iter()
        .map(|name| world.spawn("processo_filho_que_consome_a_fila", name))
        .collect();
    for (name, child) in names.iter().zip(&mut children) {
        wait_for(&world.dir.path().join(name).with_extension("ready"), child);
    }

    fs::write(world.dir.path().join("gate"), "").expect("gate");

    for child in &mut children {
        assert!(child.0.wait().expect("child").success());
    }
    let taken: Vec<Vec<String>> = names
        .iter()
        .map(|name| {
            let report = fs::read_to_string(world.dir.path().join(name)).expect("report");
            report.lines().map(str::to_owned).collect()
        })
        .collect();
    let all: BTreeSet<&String> = taken.iter().flatten().collect();
    assert_eq!(
        (taken[0].len() + taken[1].len(), all.len()),
        (200, 200),
        "{:?}",
        taken[0].len()
    );
}
