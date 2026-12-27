use std::time::Instant;

use brain::{
    Found, Language, Measured, Question, Row, Run, Without, bootstrap, ranking, score, summarize, without_common_words,
};
use kernel::SourceRef;
use spaces::{SearchScope, Spaces};
use time::OffsetDateTime;

use crate::assistant::Assistant;

// What can be compared. Nothing here changes how the app searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Words,
    WordsWithoutCommon,
    Hybrid,
    HybridWithoutCommon,
}

impl Variant {
    pub const ALL: [Self; 4] = [
        Self::Hybrid,
        Self::HybridWithoutCommon,
        Self::Words,
        Self::WordsWithoutCommon,
    ];

    // How a run names it in the database.
    pub fn code(self) -> &'static str {
        match self {
            Self::Words => "words",
            Self::WordsWithoutCommon => "words-without-common",
            Self::Hybrid => "hybrid",
            Self::HybridWithoutCommon => "hybrid-without-common",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|variant| variant.code() == code)
    }

    fn by_meaning(self) -> bool {
        matches!(self, Self::Hybrid | Self::HybridWithoutCommon)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Words => "Só palavras",
            Self::WordsWithoutCommon => "Só palavras, sem as muito comuns",
            Self::Hybrid => "Palavras e significado (atual)",
            Self::HybridWithoutCommon => "Palavras sem as muito comuns, e significado",
        }
    }
}

fn refused(without: Without) -> String {
    let reason = match without {
        Without::Model => "o modelo não está instalado",
        Without::Index => "o conteúdo ainda não foi indexado para a busca por significado",
        Without::PreviousModel => "o modelo que indexou o conteúdo não está mais no computador",
        Without::Failure => "o cálculo do significado falhou",
    };
    format!("Não foi possível medir a busca por significado: {reason}.")
}

fn retrieve(
    assistant: &Assistant,
    variant: Variant,
    scope: &SearchScope,
    question: &str,
) -> Result<Vec<Found>, String> {
    let failed = |_| "A busca falhou ao ler o índice no banco de dados.".to_owned();
    let words = match variant {
        Variant::Words | Variant::Hybrid => question.to_owned(),
        Variant::WordsWithoutCommon | Variant::HybridWithoutCommon => without_common_words(question),
    };
    match variant {
        Variant::Words | Variant::WordsWithoutCommon => assistant.find_words(scope, &words).map_err(failed),
        Variant::Hybrid | Variant::HybridWithoutCommon => assistant
            .find_meaning_of(scope, question, &words)
            .map_err(failed)?
            .map_err(refused),
    }
}

fn absent(assistant: &Assistant, scope: &SearchScope, expected: &[SourceRef]) -> Result<usize, String> {
    let mut held = Vec::new();
    for space in scope.spaces() {
        held.extend(assistant.index.sources(space).map_err(|error| error.to_string())?);
    }
    Ok(expected.iter().filter(|source| !held.contains(source)).count())
}

fn measure(
    assistant: &Assistant,
    variant: Variant,
    scope: &SearchScope,
    question: &Question,
) -> Result<Measured, String> {
    let started = Instant::now();
    let found = retrieve(assistant, variant, scope, &question.text)?;
    Ok(Measured {
        language: question.language,
        time: started.elapsed(),
        scores: score(&ranking(&found), &question.expected),
    })
}

pub fn evaluate(
    assistant: &Assistant,
    spaces: Spaces<'_>,
    questions: &[Question],
    variants: [Variant; 2],
    id: String,
    at: OffsetDateTime,
) -> Result<Run, String> {
    let mut asked = Vec::new();
    for question in questions {
        if let Ok(scope) = spaces.search_scope(question.space) {
            asked.push((question, scope));
        }
    }
    let Some((first, scope)) = asked.first() else {
        return Err("Não há pergunta de um estudo ou projeto ativo para avaliar.".to_owned());
    };
    // Loading the model is not part of any answer's time.
    for variant in variants {
        retrieve(assistant, variant, scope, &first.text)?;
    }
    let mut measured: [Vec<Measured>; 2] = Default::default();
    let mut missing = 0;
    for (number, (question, scope)) in asked.iter().enumerate() {
        missing += absent(assistant, scope, &question.expected)?;
        // Who goes second finds the database warm, so they take turns.
        for turn in [number % 2, (number + 1) % 2] {
            let (Some(variant), Some(list)) = (variants.get(turn), measured.get_mut(turn)) else {
                continue;
            };
            list.push(measure(assistant, *variant, scope, question)?);
        }
    }
    let [one, other] = &measured;
    let differences: Vec<f64> = one
        .iter()
        .zip(other)
        .map(|(one, other)| other.scores.ndcg - one.scores.ndcg)
        .collect();
    let languages = std::iter::once(None).chain(Language::ALL.into_iter().map(Some));
    let rows = languages
        .filter_map(|language| {
            let of = |list: &[Measured]| {
                summarize(
                    list.iter()
                        .filter(|one| language.is_none_or(|wanted| one.language == wanted)),
                )
            };
            Some(Row {
                language,
                summaries: [of(one)?, of(other)?],
            })
        })
        .collect();
    let difference = bootstrap(&differences).ok_or_else(|| "Não há pergunta para avaliar.".to_owned())?;
    let model = if variants.into_iter().any(Variant::by_meaning) {
        let active = assistant.index.active_model().map_err(|error| error.to_string())?;
        active.map(|model| model.name.0)
    } else {
        None
    };
    Ok(Run {
        id,
        at,
        variants: variants.map(|variant| variant.code().to_owned()),
        model,
        rows,
        difference,
        skipped: questions.len() - asked.len(),
        absent: missing,
    })
}
