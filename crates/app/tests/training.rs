#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use adapter_fsrs::{FsrsScheduler, FsrsTrainer};
use app::IsolatedTrainer;
use cards::{Face, ModelTrainer, PastReview, Rating, ReviewSequence, Scheduler, TrainerError, Trial, UnitId};
use kernel::{CardId, UuidV7};
use time::macros::datetime;

const APP: &str = env!("CARGO_BIN_EXE_rodolfo-second-brain");
const PARENT: &str = "BRAIN_TEST_TRAINING_PARENT";

fn sequences(cards: u64) -> Vec<ReviewSequence> {
    let start = datetime!(2026-01-01 12:00 UTC);
    (0..cards)
        .map(|card| ReviewSequence {
            unit: UnitId {
                card: CardId::from(UuidV7::from_parts(1_000 + card * 7, [3; 10])),
                face: Face::Forward,
            },
            reviews: (0..6)
                .map(|review| PastReview {
                    at: start + time::Duration::hours(card as i64) + time::Duration::days(review * review),
                    rating: if (card + review as u64).is_multiple_of(5) {
                        Rating::Again
                    } else {
                        Rating::Good
                    },
                })
                .collect(),
        })
        .collect()
}

fn isolated() -> IsolatedTrainer {
    IsolatedTrainer::new(PathBuf::from(APP))
}

fn alive(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    let found = Command::new("tasklist")
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist");
    String::from_utf8_lossy(&found.stdout).contains(&format!("\"{pid}\""))
}

fn announced(path: &Path) -> u32 {
    let started = Instant::now();
    loop {
        let pid = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| text.trim().parse().ok());
        if let Some(pid) = pid {
            return pid;
        }
        assert!(started.elapsed() < Duration::from_secs(30), "no child");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn gone(pid: u32) {
    let started = Instant::now();
    while alive(pid) {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "process {pid} still running"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn o_treino_em_outro_processo_da_o_mesmo_resultado() {
    let study = sequences(90);
    let others: Vec<ReviewSequence> = sequences(40)
        .into_iter()
        .map(|mut sequence| {
            sequence.unit.face = Face::Cloze(2);
            sequence
        })
        .collect();
    let active = FsrsScheduler.default_model();
    let trial = Trial {
        study: &study,
        others: &others,
        cut: datetime!(2026-01-18 00:00 UTC),
        active: &active,
    };

    let direct = FsrsTrainer.compare(trial.clone()).expect("direct");
    assert_eq!(isolated().compare(trial).expect("isolated"), direct);
    let direct = FsrsTrainer.fit(&study).expect("direct");
    assert_eq!(isolated().fit(&study).expect("isolated"), direct);
}

#[test]
fn os_erros_do_treino_atravessam_o_processo() {
    assert_eq!(isolated().fit(&[]), Err(TrainerError::NotEnoughData));
}

#[test]
fn filho_que_nunca_termina_e_morto_no_prazo() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid = dir.path().join("pid");
    let trainer = isolated()
        .with_variable("BRAIN_TEST_TRAINER", "hang")
        .with_variable("BRAIN_TEST_TRAINER_PID", &pid)
        .with_limit(Duration::from_secs(3));
    let started = Instant::now();

    let outcome = trainer.fit(&sequences(10));

    assert!(matches!(outcome, Err(TrainerError::Failed(_))), "{outcome:?}");
    assert!(started.elapsed() < Duration::from_secs(20));
    gone(announced(&pid));
    assert!(isolated().fit(&sequences(10)).is_ok());
}

#[test]
fn saida_malformada_vira_uma_falha_comum() {
    for mode in ["garbage", "truncated", "crash"] {
        let outcome = isolated().with_variable("BRAIN_TEST_TRAINER", mode).fit(&sequences(10));

        assert!(matches!(outcome, Err(TrainerError::Failed(_))), "{mode}: {outcome:?}");
    }
}

#[test]
fn pai_que_espera_o_treino() {
    let Some(pid) = std::env::var_os(PARENT) else {
        return;
    };
    let _ = isolated()
        .with_variable("BRAIN_TEST_TRAINER", "hang")
        .with_variable("BRAIN_TEST_TRAINER_PID", pid)
        .fit(&sequences(10));
}

#[test]
fn fechar_o_app_durante_o_treino_nao_deixa_o_processo() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid = dir.path().join("pid");
    let mut parent = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "pai_que_espera_o_treino"])
        .env(PARENT, &pid)
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("parent");
    let child = announced(&pid);
    assert!(alive(child));

    // Terminated, not closed: nothing of the parent gets to run.
    parent.kill().expect("kill");
    parent.wait().expect("wait");

    gone(child);
}
