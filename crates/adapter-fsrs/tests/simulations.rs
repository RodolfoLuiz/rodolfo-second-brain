#![cfg(test)]
#![allow(clippy::print_stderr)]

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use cards::{Rating, TuningOutcome};
use support::{Lab, User, history};
use time::{Duration, OffsetDateTime};

// Each training uses up to two threads of its own; the machine is shared.
const WORKERS: usize = 2;
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

type History = Vec<Vec<(OffsetDateTime, Rating)>>;

fn activates(study: &History, neighbor: Option<&History>) -> bool {
    let lab = Lab::new();
    let space = lab.study("Estudo", "a", study);
    if let Some(neighbor) = neighbor {
        lab.study("Vizinho", "b", neighbor);
    }
    match lab.tuning().evaluate(space).expect("evaluation") {
        TuningOutcome::Activated(_) => true,
        TuningOutcome::Kept(_) => false,
        other => panic!("not evaluated: {other:?}"),
    }
}

fn count(simulations: usize, simulate: impl Fn(u64) -> bool + Sync) -> usize {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let next = AtomicUsize::new(0);
    let hits = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= simulations {
                        break;
                    }
                    if simulate(seed as u64) {
                        hits.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    hits.into_inner()
}

// Probability of at most `hits` successes in `trials` at rate `p`, summed in logarithms.
fn cumulative(hits: usize, trials: usize, p: f64) -> f64 {
    let mut term = trials as f64 * (-p).ln_1p();
    let mut total = term.exp();
    for k in 0..hits {
        term += ((trials - k) as f64 / (k + 1) as f64 * p / (1.0 - p)).ln();
        total += term.exp();
    }
    total.min(1.0)
}

fn solve(falling: impl Fn(f64) -> f64, target: f64) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..60 {
        let middle = (low + high) / 2.0;
        if falling(middle) > target {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

// Exact (Clopper-Pearson) 95% interval of a proportion.
fn interval(hits: usize, trials: usize) -> (f64, f64) {
    let low = if hits == 0 {
        0.0
    } else {
        solve(|p| cumulative(hits - 1, trials, p), 0.975)
    };
    let high = if hits == trials {
        1.0
    } else {
        solve(|p| cumulative(hits, trials, p), 0.025)
    };
    (low, high)
}

fn report(label: &str, hits: usize, trials: usize) -> (f64, f64) {
    let (low, high) = interval(hits, trials);
    let rate = 100.0 * hits as f64 / trials as f64;
    eprintln!(
        "{label}: {hits}/{trials} = {rate:.2}% (IC 95% {:.2}% a {:.2}%)",
        low * 100.0,
        high * 100.0
    );
    (low, high)
}

fn null(label: &str, simulations: usize, reviews: usize, neighbor: Option<(User, usize)>) -> (usize, f64) {
    let user = User::default_memory();
    let hits = count(simulations, |seed| {
        let study = history(&user, 1_000_000 + seed, reviews);
        let neighbor = neighbor
            .as_ref()
            .map(|(other, size)| history(other, 2_000_000 + seed, *size));
        activates(&study, neighbor.as_ref())
    });
    (hits, report(label, hits, simulations).1)
}

fn power(label: &str, user: &User, simulations: usize, reviews: usize) -> usize {
    let hits = count(simulations, |seed| {
        activates(&history(user, 3_000_000 + seed, reviews), None)
    });
    report(label, hits, simulations);
    hits
}

#[test]
fn memoria_diferente_com_dados_suficientes_ativa_o_candidato() {
    assert!(power("esquece mais", &User::forgetful(), 6, 12_000) >= 5);
    assert!(power("esquece menos", &User::retentive(), 6, 12_000) >= 5);
}

#[test]
fn memoria_igual_ao_padrao_raramente_troca_de_modelo() {
    let (hits, _) = null("padrao nos minimos", 60, 500, None);

    assert!(hits <= 3, "{hits} activations in 60");
}

#[test]
fn o_intervalo_exato_confere_com_valores_conhecidos() {
    let (low, high) = interval(0, 20);
    assert!(low == 0.0 && (high - 0.1684).abs() < 1e-3, "{high}");
    let (low, high) = interval(5, 100);
    assert!(
        (low - 0.0164).abs() < 1e-3 && (high - 0.1128).abs() < 1e-3,
        "{low} {high}"
    );
    let (low, high) = interval(198, 200);
    assert!(
        (low - 0.9643).abs() < 1e-3 && (high - 0.9988).abs() < 1e-3,
        "{low} {high}"
    );
}

fn assert_below_five_percent(high: f64) {
    assert!(high <= 0.05, "upper bound {high}");
}

#[test]
#[ignore = "estatística completa: minutos"]
fn falso_positivo_nos_minimos() {
    assert_below_five_percent(null("padrao, 500 revisoes", 8_000, 500, None).1);
}

#[test]
#[ignore = "estatística completa: minutos"]
fn falso_positivo_com_mais_dados() {
    assert_below_five_percent(null("padrao, 2500 revisoes", 1_000, 2_500, None).1);
    assert_below_five_percent(null("padrao, 12000 revisoes", 300, 12_000, None).1);
}

#[test]
#[ignore = "estatística completa: minutos"]
fn falso_positivo_com_estudo_vizinho_de_memoria_padrao() {
    let same = Some((User::default_memory(), 2_500));
    assert_below_five_percent(null("padrao, vizinho padrao", 8_000, 600, same).1);
}

#[test]
#[ignore = "estatística completa: minutos"]
fn falso_positivo_com_estudo_vizinho_diferente() {
    let different = Some((User::forgetful(), 2_500));
    assert_below_five_percent(null("padrao, vizinho que esquece mais", 4_000, 600, different).1);
}

#[test]
#[ignore = "estatística completa: minutos"]
fn falso_positivo_acumulado_em_avaliacoes_repetidas() {
    let user = User::default_memory();
    let looks: [i64; 6] = [50, 70, 90, 110, 130, 150];
    let simulations = 500;
    let hits = count(simulations, |seed| {
        let study = history(&user, 4_000_000 + seed, 4_000);
        looks.iter().any(|&day| {
            let until = support::START + Duration::days(day);
            let seen: History = study
                .iter()
                .map(|card| card.iter().copied().filter(|&(at, _)| at < until).collect::<Vec<_>>())
                .filter(|card| !card.is_empty())
                .collect();
            let scored: usize = seen.iter().map(|card| card.len() - 1).sum();
            scored >= 500 && activates(&seen, None)
        })
    });
    report("padrao, alguma troca em ate 6 avaliacoes", hits, simulations);
}

#[test]
#[ignore = "estatística completa: minutos"]
fn potencia_por_tamanho_do_historico() {
    for reviews in [500, 1_200, 2_500, 6_000] {
        power(&format!("esquece mais, {reviews}"), &User::forgetful(), 200, reviews);
        power(&format!("esquece menos, {reviews}"), &User::retentive(), 200, reviews);
    }
    for (label, user) in [
        ("esquece mais", User::forgetful()),
        ("esquece menos", User::retentive()),
    ] {
        let hits = power(&format!("{label}, 12000"), &user, 200, 12_000);
        let low = interval(hits, 200).0;
        assert!(low >= 0.80, "lower bound {low}");
    }
}
