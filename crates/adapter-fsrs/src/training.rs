use std::collections::BTreeMap;

use cards::{Candidate, Comparison, Difference, Fitted, ModelTrainer, Rating, ReviewSequence, TrainerError, Trial};
use fsrs::{
    CardPrefix, CardPrefixes, CardReviews, ComputeParametersInput, FSRS, FSRSReview,
    compute_parameters_from_card_prefixes,
};
use time::OffsetDateTime;

use crate::{ALGORITHM, SECONDS_PER_DAY, build};

const RESAMPLES: usize = 4_000;
const SEED: u64 = 2023;
const PROBABILITY_MARGIN: f64 = 0.0001;

#[derive(Debug, Clone, Copy, Default)]
pub struct FsrsTrainer;

// The histories the crate is given: it never sees a review left out of them.
#[derive(Debug, Clone)]
pub struct TrainingSet {
    prefixes: CardPrefixes,
    times: Vec<OffsetDateTime>,
}

impl TrainingSet {
    pub fn times(&self) -> &[OffsetDateTime] {
        &self.times
    }

    pub fn history_lengths(&self) -> Vec<usize> {
        self.prefixes.cards.iter().map(|card| card.reviews.len()).collect()
    }
}

struct Target {
    at: OffsetDateTime,
    prefix: CardPrefix,
    sequence: usize,
}

fn grade(rating: Rating) -> u32 {
    match rating {
        Rating::Again => 1,
        Rating::Hard => 2,
        Rating::Good => 3,
        Rating::Easy => 4,
    }
}

fn reviews(sequence: &ReviewSequence, cut: Option<OffsetDateTime>) -> Vec<FSRSReview> {
    let mut previous: Option<OffsetDateTime> = None;
    sequence
        .reviews
        .iter()
        .take_while(|review| cut.is_none_or(|cut| review.at < cut))
        .map(|review| {
            let elapsed = previous.map_or(0.0, |previous| (review.at - previous).as_seconds_f32().max(0.0));
            previous = Some(review.at);
            FSRSReview {
                rating: grade(review.rating),
                delta_t: elapsed / SECONDS_PER_DAY,
            }
        })
        .collect()
}

fn layout(sequences: &[ReviewSequence], cut: Option<OffsetDateTime>) -> (Vec<CardReviews>, Vec<Target>) {
    let mut order: Vec<usize> = (0..sequences.len()).collect();
    order.sort_by_key(|&index| sequences[index].unit);
    let mut cards = Vec::new();
    let mut targets = Vec::new();
    for sequence in order {
        let history = reviews(&sequences[sequence], cut);
        if history.len() < 2 {
            continue;
        }
        let card_index = cards.len() as u32;
        for (len, review) in (2..=history.len() as u32).zip(&sequences[sequence].reviews[1..]) {
            targets.push(Target {
                at: review.at,
                prefix: CardPrefix { card_index, len },
                sequence,
            });
        }
        cards.push(CardReviews {
            card_id: i64::from(card_index),
            reviews: history,
        });
    }
    targets.sort_by_key(|target| (target.at, target.prefix.card_index, target.prefix.len));
    (cards, targets)
}

pub fn training_set(sequences: &[ReviewSequence], cut: Option<OffsetDateTime>) -> TrainingSet {
    let (cards, targets) = layout(sequences, cut);
    TrainingSet {
        times: targets.iter().map(|target| target.at).collect(),
        prefixes: CardPrefixes {
            cards,
            prefixes: targets.into_iter().map(|target| target.prefix).collect(),
        },
    }
}

fn failed(error: fsrs::FSRSError) -> TrainerError {
    TrainerError::Failed(error.to_string())
}

fn train(set: &TrainingSet) -> Result<Vec<f32>, TrainerError> {
    if set.times.is_empty() {
        return Err(TrainerError::NotEnoughData);
    }
    compute_parameters_from_card_prefixes(&set.prefixes, ComputeParametersInput::default()).map_err(failed)
}

fn losses(model: &FSRS, cards: &[CardReviews], targets: &[CardPrefix]) -> Result<Vec<f64>, TrainerError> {
    let predictions = model
        .predict_retrievability_from_card_prefixes(cards, targets, |_| true)
        .map_err(failed)?;
    Ok(predictions
        .into_iter()
        .zip(targets)
        .map(|(recall, target)| {
            let recall = f64::from(recall).clamp(PROBABILITY_MARGIN, 1.0 - PROBABILITY_MARGIN);
            let review = cards[target.card_index as usize].reviews[target.len as usize - 1];
            if review.rating > 1 {
                -recall.ln()
            } else {
                -(1.0 - recall).ln()
            }
        })
        .collect())
}

fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

// Mean of the per-review differences and its 97.5% percentile interval, resampling whole cards.
pub fn paired_difference<K: Ord + Copy>(differences: &[(K, f64)]) -> Difference {
    let mut cards: BTreeMap<K, (f64, f64)> = BTreeMap::new();
    for &(card, difference) in differences {
        let sum = cards.entry(card).or_default();
        sum.0 += difference;
        sum.1 += 1.0;
    }
    let cards: Vec<(f64, f64)> = cards.into_values().collect();
    let ratio = |(sum, count): (f64, f64)| sum / count;
    let add = |total: (f64, f64), card: &(f64, f64)| (total.0 + card.0, total.1 + card.1);
    let mean = ratio(cards.iter().fold((0.0, 0.0), add));
    // A single card says nothing about how cards vary.
    if cards.len() < 2 {
        return Difference {
            mean,
            low: f64::NEG_INFINITY,
            high: f64::INFINITY,
        };
    }
    let mut state = SEED;
    let mut draw = || {
        let index = (u128::from(next_random(&mut state)) * cards.len() as u128) >> 64;
        &cards[index as usize]
    };
    let mut means: Vec<f64> = (0..RESAMPLES)
        .map(|_| ratio((0..cards.len()).fold((0.0, 0.0), |total, _| add(total, draw()))))
        .collect();
    means.sort_by(f64::total_cmp);
    let tail = RESAMPLES / 80;
    Difference {
        mean,
        low: means[tail],
        high: means[RESAMPLES - 1 - tail],
    }
}

impl ModelTrainer for FsrsTrainer {
    fn compare(&self, trial: Trial<'_>) -> Result<Comparison, TrainerError> {
        let active = build(trial.active).map_err(|_| TrainerError::InvalidModel)?;
        let (cards, targets) = layout(trial.study, None);
        let validation: Vec<&Target> = targets.iter().filter(|target| target.at >= trial.cut).collect();
        if validation.is_empty() {
            return Err(TrainerError::NotEnoughData);
        }
        let prefixes: Vec<CardPrefix> = validation.iter().map(|target| target.prefix).collect();
        let keys: Vec<_> = validation
            .iter()
            .map(|target| trial.study[target.sequence].unit.card)
            .collect();
        let reference = losses(&active, &cards, &prefixes)?;
        let mean = |losses: &[f64]| losses.iter().sum::<f64>() / losses.len() as f64;
        let judge = |data: &[ReviewSequence]| -> Result<Candidate, TrainerError> {
            let parameters = train(&training_set(data, Some(trial.cut)))?;
            let model = FSRS::new(&parameters).map_err(failed)?;
            let candidate = losses(&model, &cards, &prefixes)?;
            let differences: Vec<_> = keys
                .iter()
                .zip(candidate.iter().zip(&reference))
                .map(|(&card, (ours, theirs))| (card, ours - theirs))
                .collect();
            Ok(Candidate {
                log_loss: mean(&candidate),
                difference: paired_difference(&differences),
            })
        };
        let study = judge(trial.study)?;
        let general = if trial.others.is_empty() {
            study
        } else {
            judge(&[trial.study, trial.others].concat())?
        };
        Ok(Comparison {
            active_log_loss: mean(&reference),
            general,
            study,
        })
    }

    fn fit(&self, sequences: &[ReviewSequence]) -> Result<Fitted, TrainerError> {
        Ok(Fitted {
            algorithm: ALGORITHM.to_owned(),
            parameters: train(&training_set(sequences, None))?,
        })
    }
}
