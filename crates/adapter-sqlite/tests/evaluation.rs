#![cfg(test)]

use std::time::Duration;

use adapter_sqlite::Database;
use brain::{Interval, Language, Question, QuestionSet, Row, Run, Summary};
use kernel::{IdGenerator, NoteId, SourceRef, SpaceId};
use rusqlite::Connection;
use tempfile::TempDir;
use testkit::SequentialIds;
use time::OffsetDateTime;
use time::macros::datetime;

const AT: OffsetDateTime = datetime!(2026-12-27 10:00:00.5 UTC);

struct World {
    database: Database,
    raw: Connection,
    ids: SequentialIds,
    _dir: TempDir,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&dir.path().join("brain.db")).expect("open");
        let raw = Connection::open(dir.path().join("brain.db")).expect("raw");
        raw.pragma_update(None, "foreign_keys", true).expect("pragma");
        Self {
            database,
            raw,
            ids: SequentialIds::default(),
            _dir: dir,
        }
    }

    fn space(&self) -> SpaceId {
        let id = SpaceId::from(self.ids.next_id());
        let sql = format!("INSERT INTO space VALUES ('{id}', 'study', '{id}', '{id}', 0)");
        self.raw.execute_batch(&sql).expect("space");
        id
    }

    fn note(&self, space: SpaceId) -> NoteId {
        let id = NoteId::from(self.ids.next_id());
        let sql = format!("INSERT INTO note VALUES ('{id}', '{space}', 't', 't', '', 'user', 0, 1, 1, NULL, 1)");
        self.raw.execute_batch(&sql).expect("note");
        id
    }

    fn question(&self, space: SpaceId, text: &str, note: NoteId) -> Question {
        Question {
            id: self.ids.next_id().to_string(),
            language: Language::French,
            space,
            text: text.to_owned(),
            expected: vec![SourceRef::note(note)],
        }
    }
}

#[test]
fn questions_are_added_and_removed_one_at_a_time_and_come_back_in_order() {
    let world = World::new();
    let space = world.space();
    let note = world.note(space);
    let kept = world.database.evaluation();
    let first = world.question(space, "qu'est-ce que \"ça\" ?", note);
    let second = world.question(space, "outra\nlinha", note);

    kept.add(&first, AT).expect("first");
    kept.add(&second, AT + Duration::from_secs(1)).expect("second");

    assert_eq!(kept.questions(), Ok(vec![first.clone(), second.clone()]));
    kept.remove(&first.id).expect("removed");
    assert_eq!(kept.questions(), Ok(vec![second]));
}

#[test]
fn a_question_stops_neither_the_archiving_of_its_study_nor_the_purge_of_its_answer() {
    let world = World::new();
    let space = world.space();
    let note = world.note(space);
    let kept = world.database.evaluation();
    let question = world.question(space, "pergunta", note);
    kept.add(&question, AT).expect("added");

    world
        .raw
        .execute_batch(&format!(
            "UPDATE space SET archived = 1 WHERE id = '{space}'; DELETE FROM note WHERE id = '{note}';"
        ))
        .expect("archived and purged");

    assert_eq!(kept.questions(), Ok(vec![question]));
}

#[test]
fn runs_come_back_whole_and_newest_first() {
    let world = World::new();
    let kept = world.database.evaluation();
    let summary = Summary {
        questions: 2,
        recall: 0.5,
        mrr: 0.25,
        ndcg: 0.125,
        p95: Duration::from_micros(1_234),
    };
    let run = |at, model: Option<&str>| Run {
        id: world.ids.next_id().to_string(),
        at,
        variants: ["words".to_owned(), "hybrid".to_owned()],
        model: model.map(str::to_owned),
        rows: vec![
            Row {
                language: None,
                summaries: [summary, summary],
            },
            Row {
                language: Some(Language::English),
                summaries: [summary, summary],
            },
        ],
        difference: Interval {
            mean: 0.5,
            low: -0.25,
            high: 1.0,
        },
        skipped: 1,
        absent: 3,
    };
    let (older, newer) = (run(AT, None), run(AT + Duration::from_secs(60), Some("m@1")));

    kept.record(&older).expect("older");
    kept.record(&newer).expect("newer");

    assert_eq!(kept.runs(), Ok(vec![newer, older]));
}
