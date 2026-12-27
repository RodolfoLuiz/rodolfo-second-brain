use std::collections::HashSet;
use std::time::Duration;

use kernel::{SourceRef, SpaceId};
use time::OffsetDateTime;

use crate::{Found, RESULTS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Portuguese,
    English,
    French,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::Portuguese, Self::English, Self::French];

    pub fn code(self) -> &'static str {
        match self {
            Self::Portuguese => "pt",
            Self::English => "en",
            Self::French => "fr",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language| language.code() == code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub id: String,
    pub language: Language,
    pub space: SpaceId,
    pub text: String,
    pub expected: Vec<SourceRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha no conjunto de avaliação: {0}")]
pub struct QuestionSetError(pub String);

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    // `None` is every question.
    pub language: Option<Language>,
    pub summaries: [Summary; 2],
}

// One comparison, kept without any of the questions' words.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: String,
    pub at: OffsetDateTime,
    pub variants: [String; 2],
    // The embedding model the index used, when one did.
    pub model: Option<String>,
    pub rows: Vec<Row>,
    // nDCG@10 of the second minus that of the first, question by question.
    pub difference: Interval,
    // Questions whose space is archived.
    pub skipped: usize,
    // Right answers the brain does not hold, which no configuration can find.
    pub absent: usize,
}

// The user's questions, which live only in the local data, and what was measured with them.
pub trait QuestionSet: Send + Sync {
    fn questions(&self) -> Result<Vec<Question>, QuestionSetError>;
    fn add(&self, question: &Question, at: OffsetDateTime) -> Result<(), QuestionSetError>;
    fn remove(&self, id: &str) -> Result<(), QuestionSetError>;
    fn record(&self, run: &Run) -> Result<(), QuestionSetError>;
    // Newest first.
    fn runs(&self) -> Result<Vec<Run>, QuestionSetError>;
}

pub const MIN_QUESTIONS: usize = 60;
pub const MIN_PER_LANGUAGE: usize = 15;
pub const MAX_P95: Duration = Duration::from_millis(1_500);

// What the second configuration needs to replace the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Activation {
    pub questions: usize,
    pub per_language: [(Language, usize); 3],
    // The whole interval of the nDCG@10 difference is above zero.
    pub gain: bool,
    pub p95: Duration,
}

impl Activation {
    pub fn enough_questions(&self) -> bool {
        self.questions >= MIN_QUESTIONS
    }

    pub fn enough_of_each_language(&self) -> bool {
        self.per_language.iter().all(|(_, count)| *count >= MIN_PER_LANGUAGE)
    }

    pub fn fast(&self) -> bool {
        self.p95 < MAX_P95
    }

    pub fn met(&self) -> bool {
        self.enough_questions() && self.enough_of_each_language() && self.gain && self.fast()
    }
}

pub fn activation(rows: &[Row], difference: Interval) -> Activation {
    let second = |language| {
        let row = rows.iter().find(|row| row.language == language);
        row.map(|row| row.summaries[1])
    };
    let overall = second(None);
    Activation {
        questions: overall.map_or(0, |summary| summary.questions),
        per_language: Language::ALL
            .map(|language| (language, second(Some(language)).map_or(0, |summary| summary.questions))),
        gain: difference.low > 0.0,
        p95: overall.map_or(Duration::ZERO, |summary| summary.p95),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scores {
    pub recall: f64,
    pub reciprocal_rank: f64,
    pub ndcg: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    pub language: Language,
    pub scores: Scores,
    pub time: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    pub questions: usize,
    pub recall: f64,
    pub mrr: f64,
    pub ndcg: f64,
    pub p95: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

// Metrics are cut at the number of results a search shows.
const CUT: usize = RESULTS;
const RESAMPLES: usize = 10_000;
// Fixed, so that the same answers give the same interval.
const SEED: u64 = 0x5eed_b007;

pub fn ranking(found: &[Found]) -> Vec<SourceRef> {
    let mut seen = HashSet::new();
    let sources = found.iter().map(|one| one.chunk.source.clone());
    sources.filter(|source| seen.insert(source.clone())).collect()
}

fn discount(place: usize) -> f64 {
    1.0 / (place as f64 + 2.0).log2()
}

pub fn score(ranking: &[SourceRef], expected: &[SourceRef]) -> Scores {
    let expected: HashSet<&SourceRef> = expected.iter().collect();
    let places: Vec<usize> = ranking
        .iter()
        .take(CUT)
        .enumerate()
        .filter(|(_, source)| expected.contains(source))
        .map(|(place, _)| place)
        .collect();
    let ideal: f64 = (0..expected.len().min(CUT)).map(discount).sum();
    let gained: f64 = places.iter().copied().map(discount).sum();
    let share = |part: f64, whole: f64| if whole > 0.0 { part / whole } else { 0.0 };
    Scores {
        recall: share(places.len() as f64, expected.len() as f64),
        reciprocal_rank: places.first().map_or(0.0, |place| 1.0 / (*place as f64 + 1.0)),
        ndcg: share(gained, ideal),
    }
}

// Nearest rank.
pub fn p95(times: &[Duration]) -> Duration {
    let mut sorted = times.to_vec();
    sorted.sort_unstable();
    let rank = (sorted.len() * 95).div_ceil(100);
    sorted.get(rank.saturating_sub(1)).copied().unwrap_or_default()
}

fn mean(values: impl ExactSizeIterator<Item = f64>) -> f64 {
    let count = values.len().max(1) as f64;
    values.sum::<f64>() / count
}

fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

// Percentile bootstrap of the mean difference, resampling questions: 95% of confidence.
pub fn bootstrap(differences: &[f64]) -> Option<Interval> {
    let count = u64::try_from(differences.len()).ok().filter(|count| *count > 0)?;
    let mut state = SEED;
    let mut draw = || {
        let at = usize::try_from(split_mix(&mut state) % count).unwrap_or_default();
        differences.get(at).copied().unwrap_or_default()
    };
    let mut means: Vec<f64> = (0..RESAMPLES)
        .map(|_| mean((0..differences.len()).map(|_| draw())))
        .collect();
    means.sort_unstable_by(f64::total_cmp);
    let at = |thousandths: usize| means.get((RESAMPLES * thousandths / 1000).min(RESAMPLES - 1)).copied();
    Some(Interval {
        mean: mean(differences.iter().copied()),
        low: at(25)?,
        high: at(975)?,
    })
}

pub fn summarize<'a>(measured: impl IntoIterator<Item = &'a Measured>) -> Option<Summary> {
    let all: Vec<&Measured> = measured.into_iter().collect();
    if all.is_empty() {
        return None;
    }
    let times: Vec<Duration> = all.iter().map(|one| one.time).collect();
    Some(Summary {
        questions: all.len(),
        recall: mean(all.iter().map(|one| one.scores.recall)),
        mrr: mean(all.iter().map(|one| one.scores.reciprocal_rank)),
        ndcg: mean(all.iter().map(|one| one.scores.ndcg)),
        p95: p95(&times),
    })
}
