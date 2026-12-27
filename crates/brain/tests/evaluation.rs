use std::time::Duration;

use brain::{
    Chunk, Found, Interval, Language, Measured, Row, Scores, Summary, activation, bootstrap, p95, ranking, score,
    summarize, without_common_words,
};
use kernel::{ChunkId, NoteId, Sha256, SourceRef, SpaceId};

fn id<T: std::str::FromStr>(number: u128) -> T {
    let text = format!("00000000-0000-7000-8000-{number:012x}");
    text.parse().unwrap_or_else(|_| panic!("{text}"))
}

fn note(number: u128) -> SourceRef {
    SourceRef::note(id::<NoteId>(number))
}

fn notes(numbers: &[u128]) -> Vec<SourceRef> {
    numbers.iter().copied().map(note).collect()
}

fn close(found: f64, expected: f64) {
    assert!((found - expected).abs() < 1e-5, "{found} != {expected}");
}

fn assert_scores(found: Scores, recall: f64, reciprocal_rank: f64, ndcg: f64) {
    close(found.recall, recall);
    close(found.reciprocal_rank, reciprocal_rank);
    close(found.ndcg, ndcg);
}

#[test]
fn a_source_counts_once_where_its_first_excerpt_is() {
    let found: Vec<Found> = [1, 1, 2, 1, 3]
        .into_iter()
        .zip(1_u128..)
        .map(|(source, chunk)| Found {
            chunk: Chunk {
                id: id::<ChunkId>(chunk),
                space: id::<SpaceId>(9),
                source: note(source),
                hash: Sha256::from_bytes([0; 32]),
                title: String::new(),
                headings: Vec::new(),
                body: String::new(),
            },
            score: 1.0,
        })
        .collect();

    assert_eq!(ranking(&found), notes(&[1, 2, 3]));
}

#[test]
fn metrics_match_cases_worked_out_by_hand() {
    // Right answers in places 2 and 4: (1/log2 3 + 1/log2 5) / (1 + 1/log2 3).
    assert_scores(score(&notes(&[7, 1, 8, 2]), &notes(&[1, 2])), 1.0, 0.5, 0.650_92);
    assert_scores(score(&notes(&[1, 7]), &notes(&[1])), 1.0, 1.0, 1.0);
    // Half found, in place 3: 0.5 / (1 + 1/log2 3).
    assert_scores(score(&notes(&[7, 8, 1]), &notes(&[1, 2])), 0.5, 1.0 / 3.0, 0.306_57);
    assert_scores(score(&[], &notes(&[1])), 0.0, 0.0, 0.0);
}

#[test]
fn only_the_first_ten_count() {
    let eleventh: Vec<u128> = (100..110).chain([1]).collect();
    assert_scores(score(&notes(&eleventh), &notes(&[1])), 0.0, 0.0, 0.0);

    // Twelve right answers and ten places: the ideal fills the ten.
    let twelve: Vec<u128> = (1..13).collect();
    assert_scores(score(&notes(&twelve), &notes(&twelve)), 10.0 / 12.0, 1.0, 1.0);
}

#[test]
fn p95_is_the_nearest_rank() {
    let times: Vec<Duration> = (1..=20).rev().map(Duration::from_millis).collect();

    assert_eq!(p95(&times), Duration::from_millis(19));
    assert_eq!(p95(&times[..1]), Duration::from_millis(20));
    assert_eq!(p95(&[]), Duration::ZERO);
}

#[test]
fn the_interval_resamples_whole_questions_and_repeats_itself() {
    let same = bootstrap(&[0.1; 30]).expect("interval");
    close(same.mean, 0.1);
    close(same.low, 0.1);
    close(same.high, 0.1);

    // Of four questions one gained 1: a resample holds it four times in 0.4% of cases, three or more in 5%.
    let skewed = bootstrap(&[0.0, 0.0, 0.0, 1.0]).expect("interval");
    close(skewed.mean, 0.25);
    close(skewed.low, 0.0);
    close(skewed.high, 0.75);
    assert_eq!(bootstrap(&[0.0, 0.0, 0.0, 1.0]), Some(skewed));
    assert_eq!(bootstrap(&[]), None);
}

#[test]
fn a_summary_is_the_mean_of_each_metric_and_the_p95_of_the_times() {
    let measured = |recall, millis| Measured {
        language: Language::English,
        scores: Scores {
            recall,
            reciprocal_rank: recall / 2.0,
            ndcg: recall / 4.0,
        },
        time: Duration::from_millis(millis),
    };

    let summary = summarize(&[measured(1.0, 30), measured(0.0, 10)]).expect("summary");

    assert_eq!(summary.questions, 2);
    close(summary.recall, 0.5);
    close(summary.mrr, 0.25);
    close(summary.ndcg, 0.125);
    assert_eq!(summary.p95, Duration::from_millis(30));
    assert_eq!(summarize(&[]), None);
}

#[test]
fn common_words_leave_the_question_unless_nothing_else_is_in_it() {
    assert_eq!(without_common_words("O que é a atenção de uma rede?"), "atenção rede?");
    assert_eq!(without_common_words("what is the BGE-M3 for"), "BGE-M3");
    assert_eq!(
        without_common_words("qu'est-ce que le gradient dans l'apprentissage"),
        "gradient apprentissage"
    );
    assert_eq!(without_common_words("o que é"), "o que é");
}

fn rows(counts: [usize; 3], p95_of_second: u64) -> Vec<Row> {
    let summary = |questions, millis| Summary {
        questions,
        recall: 1.0,
        mrr: 1.0,
        ndcg: 1.0,
        p95: Duration::from_millis(millis),
    };
    let row = |language, questions| Row {
        language,
        summaries: [summary(questions, 9_000), summary(questions, p95_of_second)],
    };
    let languages = Language::ALL.into_iter().zip(counts).filter(|(_, count)| *count > 0);
    std::iter::once(row(None, counts.iter().sum()))
        .chain(languages.map(|(language, count)| row(Some(language), count)))
        .collect()
}

fn interval(low: f64) -> Interval {
    Interval {
        mean: 0.1,
        low,
        high: 0.2,
    }
}

#[test]
fn the_activation_rule_is_told_item_by_item_at_its_limits() {
    let met = activation(&rows([30, 15, 15], 1_499), interval(0.001));
    assert!(met.enough_questions() && met.enough_of_each_language() && met.gain && met.fast() && met.met());

    let few = activation(&rows([29, 15, 15], 1_499), interval(0.001));
    assert_eq!((few.questions, few.enough_questions(), few.met()), (59, false, false));
    assert!(few.enough_of_each_language());

    let lopsided = activation(&rows([46, 14, 0], 1_499), interval(0.001));
    assert!(lopsided.enough_questions() && !lopsided.enough_of_each_language() && !lopsided.met());
    assert_eq!(
        lopsided.per_language,
        [
            (Language::Portuguese, 46),
            (Language::English, 14),
            (Language::French, 0)
        ]
    );

    let uncertain = activation(&rows([30, 15, 15], 1_499), interval(0.0));
    assert!(!uncertain.gain && !uncertain.met());

    let slow = activation(&rows([30, 15, 15], 1_500), interval(0.001));
    assert_eq!(slow.p95, Duration::from_millis(1_500));
    assert!(!slow.fast() && !slow.met());
}
