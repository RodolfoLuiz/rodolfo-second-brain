use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::str::{FromStr, SplitWhitespace};
use std::time::Duration;

use adapter_fsrs::FsrsTrainer;
use adapter_llm::run_in_background;
use cards::{
    Candidate, Comparison, Difference, Face, Fitted, MemoryModel, ModelTrainer, PastReview, Rating, ReviewSequence,
    TrainerError, Trial, UnitId,
};
use kernel::{CardId, UuidV7};
use sync::{CancelToken, ProviderError};
use time::OffsetDateTime;

pub const TRAINER_ARGUMENT: &str = "--train-memory-model";

// A comparison of 96.000 reviews takes under a second in release; only a stuck training gets here.
const LIMIT: Duration = Duration::from_secs(120);
const MAX_ANSWER: usize = 64 * 1024;
const END: &str = "end";
const NANOS_PER_MILLI: i128 = 1_000_000;

// Trains in a process of its own: only instants, ratings and card ordinals go to it, never text.
#[derive(Debug, Clone)]
pub struct IsolatedTrainer {
    program: PathBuf,
    variables: Vec<(OsString, OsString)>,
    limit: Duration,
    cancel: CancelToken,
}

impl IsolatedTrainer {
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            variables: Vec::new(),
            limit: LIMIT,
            cancel: CancelToken::default(),
        }
    }

    pub fn with_limit(self, limit: Duration) -> Self {
        Self { limit, ..self }
    }

    pub fn with_variable(mut self, name: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.variables
            .push((name.as_ref().to_owned(), value.as_ref().to_owned()));
        self
    }

    fn ask(&self, request: String) -> Result<String, TrainerError> {
        let mut command = Command::new(&self.program);
        command.arg(TRAINER_ARGUMENT);
        command.envs(self.variables.iter().map(|(name, value)| (name, value)));
        let answer = run_in_background(command, request.into_bytes(), MAX_ANSWER, self.limit, &self.cancel);
        let (succeeded, output) = answer.map_err(|error| {
            failed(match error {
                ProviderError::TimedOut => "o treino passou do prazo e foi encerrado",
                _ => "o processo de treino não pôde ser executado",
            })
        })?;
        let text = String::from_utf8(output).ok().filter(|_| succeeded);
        let answer = text.as_deref().and_then(|text| {
            let (answer, rest) = text.split_once('\n')?;
            (rest == "end\n").then(|| answer.to_owned())
        });
        answer.ok_or_else(|| failed("o processo de treino não respondeu"))
    }
}

fn failed(why: &str) -> TrainerError {
    TrainerError::Failed(why.to_owned())
}

fn malformed() -> TrainerError {
    failed("resposta inválida do processo de treino")
}

fn refusal(answer: &str) -> TrainerError {
    match answer {
        "invalid_model" => TrainerError::InvalidModel,
        "not_enough" => TrainerError::NotEnoughData,
        _ => malformed(),
    }
}

impl ModelTrainer for IsolatedTrainer {
    fn compare(&self, trial: Trial<'_>) -> Result<Comparison, TrainerError> {
        let ordinals = ordinals(trial.study.iter().chain(trial.others));
        let mut request = format!("compare {}\n", millis(trial.cut));
        write_model(&mut request, trial.active);
        write_sequences(&mut request, trial.study, &ordinals);
        write_sequences(&mut request, trial.others, &ordinals);
        let answer = self.ask(request)?;
        let Some(numbers) = answer.strip_prefix("compare ") else {
            return Err(refusal(&answer));
        };
        let mut words = numbers.split_whitespace();
        let mut number = || next::<f64>(&mut words).ok_or_else(malformed);
        Ok(Comparison {
            active_log_loss: number()?,
            general: candidate(&mut number)?,
            study: candidate(&mut number)?,
        })
    }

    fn fit(&self, sequences: &[ReviewSequence]) -> Result<Fitted, TrainerError> {
        let mut request = "fit\n".to_owned();
        write_sequences(&mut request, sequences, &ordinals(sequences.iter()));
        let answer = self.ask(request)?;
        let Some(fitted) = answer.strip_prefix("fit ") else {
            return Err(refusal(&answer));
        };
        let mut words = fitted.split_whitespace();
        let algorithm = words.next().ok_or_else(malformed)?.to_owned();
        let parameters = words.map(str::parse).collect::<Result<Vec<f32>, _>>();
        let parameters = parameters
            .ok()
            .filter(|found| !found.is_empty())
            .ok_or_else(malformed)?;
        Ok(Fitted { algorithm, parameters })
    }
}

fn candidate(number: &mut impl FnMut() -> Result<f64, TrainerError>) -> Result<Candidate, TrainerError> {
    Ok(Candidate {
        log_loss: number()?,
        difference: Difference {
            mean: number()?,
            low: number()?,
            high: number()?,
        },
    })
}

// The cards keep their relative order, which the training and the bootstrap follow.
fn ordinals<'a>(sequences: impl Iterator<Item = &'a ReviewSequence>) -> BTreeMap<CardId, u64> {
    let cards: BTreeSet<CardId> = sequences.map(|sequence| sequence.unit.card).collect();
    cards.into_iter().zip(0..).collect()
}

fn millis(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / NANOS_PER_MILLI).unwrap_or(i64::MAX)
}

fn instant(millis: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(millis) * NANOS_PER_MILLI).ok()
}

fn write_model(request: &mut String, model: &MemoryModel) {
    let _ = write!(request, "{} {}", model.id.as_str(), model.algorithm);
    for parameter in &model.parameters {
        let _ = write!(request, " {parameter}");
    }
    request.push('\n');
}

fn write_sequences(request: &mut String, sequences: &[ReviewSequence], ordinals: &BTreeMap<CardId, u64>) {
    let _ = writeln!(request, "{}", sequences.len());
    for sequence in sequences {
        let face = match sequence.unit.face {
            Face::Forward => 0,
            Face::Reverse => 1,
            Face::Cloze(number) => u32::from(number) + 1,
        };
        let card = ordinals.get(&sequence.unit.card).copied().unwrap_or_default();
        let _ = write!(request, "{card} {face}");
        for review in &sequence.reviews {
            let rating = Rating::ALL.iter().position(|&known| known == review.rating);
            let _ = write!(request, " {}:{}", millis(review.at), rating.unwrap_or_default());
        }
        request.push('\n');
    }
}

fn next<T: FromStr>(words: &mut SplitWhitespace<'_>) -> Option<T> {
    words.next()?.parse().ok()
}

fn read_model(line: &str) -> Option<MemoryModel> {
    let mut words = line.split_whitespace();
    Some(MemoryModel {
        id: next(&mut words)?,
        algorithm: next(&mut words)?,
        parameters: words.map(str::parse).collect::<Result<_, _>>().ok()?,
    })
}

fn read_sequences<'a>(lines: &mut impl Iterator<Item = &'a str>) -> Option<Vec<ReviewSequence>> {
    let count: usize = lines.next()?.parse().ok()?;
    let mut sequences = Vec::new();
    for _ in 0..count {
        let mut words = lines.next()?.split_whitespace();
        let card = CardId::from(UuidV7::from_parts(next(&mut words)?, [0; 10]));
        let face = match next::<u32>(&mut words)? {
            0 => Face::Forward,
            1 => Face::Reverse,
            number => Face::Cloze(u16::try_from(number - 1).ok()?),
        };
        let reviews = words
            .map(|word| {
                let (at, rating) = word.split_once(':')?;
                Some(PastReview {
                    at: instant(at.parse().ok()?)?,
                    rating: *Rating::ALL.get(rating.parse::<usize>().ok()?)?,
                })
            })
            .collect::<Option<_>>()?;
        sequences.push(ReviewSequence {
            unit: UnitId { card, face },
            reviews,
        });
    }
    Some(sequences)
}

fn answer(request: &str) -> Option<String> {
    let mut lines = request.lines();
    let mut header = lines.next()?.split_whitespace();
    let outcome = match header.next()? {
        "compare" => {
            let cut = instant(next(&mut header)?)?;
            let active = read_model(lines.next()?)?;
            let study = read_sequences(&mut lines)?;
            let others = read_sequences(&mut lines)?;
            let trial = Trial {
                study: &study,
                others: &others,
                cut,
                active: &active,
            };
            FsrsTrainer.compare(trial).map(|found| {
                let mut line = format!("compare {}", found.active_log_loss);
                for candidate in [found.general, found.study] {
                    let Difference { mean, low, high } = candidate.difference;
                    let _ = write!(line, " {} {mean} {low} {high}", candidate.log_loss);
                }
                line
            })
        }
        "fit" => FsrsTrainer.fit(&read_sequences(&mut lines)?).map(|fitted| {
            let mut line = format!("fit {}", fitted.algorithm);
            for parameter in fitted.parameters {
                let _ = write!(line, " {parameter}");
            }
            line
        }),
        _ => return None,
    };
    match outcome {
        Ok(line) => Some(line),
        Err(TrainerError::InvalidModel) => Some("invalid_model".to_owned()),
        Err(TrainerError::NotEnoughData) => Some("not_enough".to_owned()),
        Err(TrainerError::Failed(_)) => None,
    }
}

// Lets the tests play a training that hangs or breaks; release builds ignore the variable.
fn misbehave(output: &mut impl Write) -> Option<ExitCode> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("BRAIN_TEST_TRAINER").ok()?.as_str() {
        "hang" => {
            if let Some(path) = std::env::var_os("BRAIN_TEST_TRAINER_PID") {
                let _ = std::fs::write(path, std::process::id().to_string());
            }
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        "garbage" => {
            let _ = output.write_all(b"fit nada\nend\n");
            Some(ExitCode::SUCCESS)
        }
        "truncated" => {
            let _ = output.write_all(b"fit fsrs-7 1 2");
            Some(ExitCode::SUCCESS)
        }
        "crash" => Some(ExitCode::FAILURE),
        _ => None,
    }
}

pub fn serve_training(mut input: impl Read, mut output: impl Write) -> ExitCode {
    let mut request = String::new();
    if input.read_to_string(&mut request).is_err() {
        return ExitCode::FAILURE;
    }
    if let Some(code) = misbehave(&mut output) {
        return code;
    }
    let written = answer(&request).map(|line| writeln!(output, "{line}\n{END}"));
    match written {
        Some(Ok(())) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
