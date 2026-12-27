use cards::{Cause, Evaluation, Level};
use time::OffsetDateTime;

pub fn date(at: OffsetDateTime) -> String {
    format!("{:02}/{:02}/{}", at.day(), u8::from(at.month()), at.year())
}

pub fn percent(retention: f64) -> String {
    let tenths = (retention * 1000.0).round() / 10.0;
    format!("{tenths}%").replace('.', ",")
}

pub fn minutes(seconds: f64) -> String {
    if seconds < 60.0 {
        return "menos de 1 min".to_owned();
    }
    format!("{:.0} min", seconds / 60.0)
}

pub fn reviews_per_day(reviews: f64) -> String {
    if reviews > 0.0 && reviews < 1.0 {
        return "menos de 1".to_owned();
    }
    format!("{reviews:.0}")
}

fn loss(value: f64) -> String {
    format!("{value:.3}").replace('.', ",")
}

pub fn level_name(level: Level) -> &'static str {
    match level {
        Level::Default => "Modelo padrão",
        Level::General => "Modelo geral",
        Level::Study => "Modelo próprio do estudo",
    }
}

pub fn in_use(level: Level, since: Option<(Cause, OffsetDateTime)>) -> String {
    let about = match level {
        Level::Default => "os parâmetros que vêm com o app",
        Level::General => "ajustado com as revisões de todos os estudos",
        Level::Study => "ajustado com as revisões dos seus estudos, escolhido para este",
    };
    let since = match since {
        Some((Cause::Evaluation, at)) => format!(", em uso desde {}", date(at)),
        Some((Cause::Restored, at)) => format!(", reativado por você em {}", date(at)),
        Some((Cause::Pinned, at)) => format!(", fixado em {} quando o ajuste foi desligado", date(at)),
        None => String::new(),
    };
    format!("{}: {about}{since}.", level_name(level))
}

pub fn missing(reviews: u32) -> String {
    let next = match reviews {
        0 => "Já há revisões suficientes para avaliar uma troca.".to_owned(),
        1 => "Falta 1 revisão para poder avaliar uma troca.".to_owned(),
        count => format!("Faltam {count} revisões para poder avaliar uma troca."),
    };
    format!("{next} A primeira resposta de cada card não conta, e a adaptação costuma exigir milhares de revisões.")
}

// `activated` is the level of the version the evaluation switched to, when it did.
pub fn evaluation(one: &Evaluation, activated: Option<Level>) -> String {
    let comparison = one.comparison;
    let better = comparison.general.difference.mean < 0.0 || comparison.study.difference.mean < 0.0;
    let outcome = match activated {
        Some(Level::Study) => "o modelo passou a ser o próprio do estudo, que previu melhor as revisões recentes",
        Some(_) => "o modelo passou a ser o geral, que previu melhor as revisões recentes",
        None if better => "o modelo foi mantido: um candidato foi melhor na média, mas a diferença pode ser acaso",
        None => "o modelo foi mantido: nenhum candidato previu melhor as revisões recentes",
    };
    format!(
        "{}: {outcome}. Treino com {} revisões deste estudo, comparação em {} mais recentes. Erro de previsão \
         (menor é melhor): em uso {}; geral {}; do estudo {}.",
        date(one.at),
        one.training,
        one.validation,
        loss(comparison.active_log_loss),
        loss(comparison.general.log_loss),
        loss(comparison.study.log_loss),
    )
}

#[cfg(test)]
mod tests {
    use cards::{Candidate, Comparison, Difference, MemoryModel};
    use time::macros::datetime;

    use super::*;

    fn evaluated(general: f64) -> Evaluation {
        let candidate = |mean: f64| Candidate {
            log_loss: 0.4 + mean,
            difference: Difference {
                mean,
                low: mean - 0.05,
                high: mean + 0.05,
            },
        };
        Evaluation {
            space: "01920000-0000-7000-8000-000000000001".parse().expect("id"),
            at: datetime!(2026-03-05 12:00 UTC),
            cut: datetime!(2026-02-01 12:00 UTC),
            training: 480,
            general_training: 900,
            validation: 120,
            active: MemoryModel {
                id: "fsrs-7/padrao".parse().expect("id"),
                algorithm: "fsrs-7".to_owned(),
                parameters: Vec::new(),
            },
            comparison: Comparison {
                active_log_loss: 0.4,
                general: candidate(general),
                study: candidate(0.02),
            },
            activated: None,
        }
    }

    #[test]
    fn an_evaluation_reads_as_a_sentence() {
        assert_eq!(
            evaluation(&evaluated(-0.01), None),
            "05/03/2026: o modelo foi mantido: um candidato foi melhor na média, mas a diferença pode ser acaso. \
             Treino com 480 revisões deste estudo, comparação em 120 mais recentes. Erro de previsão (menor é \
             melhor): em uso 0,400; geral 0,390; do estudo 0,420."
        );
        assert!(evaluation(&evaluated(0.01), None).contains("nenhum candidato"));
        assert!(evaluation(&evaluated(-0.1), Some(Level::General)).contains("passou a ser o geral"));
    }

    #[test]
    fn the_missing_reviews_never_promise_a_date() {
        assert!(missing(426).starts_with("Faltam 426 revisões"));
        assert!(missing(1).starts_with("Falta 1 revisão"));
        assert!(missing(0).starts_with("Já há"));
        assert!(missing(0).contains("milhares"));
    }

    #[test]
    fn loads_are_rounded_for_reading() {
        assert_eq!(minutes(59.0), "menos de 1 min");
        assert_eq!(minutes(1_230.0), "20 min");
        assert_eq!(reviews_per_day(0.2), "menos de 1");
        assert_eq!(percent(0.875), "87,5%");
    }
}
