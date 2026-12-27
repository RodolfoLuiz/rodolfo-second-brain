use cards::{CardContent, MAX_BATCH};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::refusal::Refusal;

pub(crate) const MAX_BODY_CHARS: usize = 100_000;
pub(crate) const MAX_TAGS: usize = 20;
pub(crate) const MAX_QUESTION_CHARS: usize = 2_000;
pub(crate) const LIST_DEFAULT: usize = 50;
pub(crate) const LIST_MAX: usize = 100;
pub(crate) const PAGE_DEFAULT: usize = 20_000;
pub(crate) const PAGE_MAX: usize = 50_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListNotes {
    pub space: Option<String>,
    #[serde(default)]
    pub offset: usize,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadNote {
    pub space: Option<String>,
    pub id: String,
    #[serde(default)]
    pub offset: usize,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateNote {
    pub space: Option<String>,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateNote {
    pub space: Option<String>,
    pub id: String,
    pub revision: u64,
    pub title: Option<String>,
    pub body: Option<String>,
    pub tags: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SearchBrain {
    pub space: Option<String>,
    pub question: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SpaceOnly {
    pub space: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FindSimilar {
    pub space: Option<String>,
    pub card: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProposeCards {
    pub space: Option<String>,
    pub cards: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Card {
    Basic {
        front: String,
        back: String,
        source: Option<String>,
    },
    Reversible {
        front: String,
        back: String,
        source: Option<String>,
    },
    Cloze {
        text: String,
        source: Option<String>,
    },
}

pub(crate) fn card(value: Value) -> Option<(CardContent, Option<String>)> {
    Some(match serde_json::from_value(value).ok()? {
        Card::Basic { front, back, source } => (CardContent::Basic { front, back }, source),
        Card::Reversible { front, back, source } => (CardContent::Reversible { front, back }, source),
        Card::Cloze { text, source } => (CardContent::Cloze { text }, source),
    })
}

fn invalid(message: impl Into<String>) -> Refusal {
    Refusal::new("invalid_arguments", message)
}

// The parser's own message would quote what was sent.
pub(crate) fn parse<T: DeserializeOwned>(arguments: Map<String, Value>) -> Result<T, Refusal> {
    serde_json::from_value(Value::Object(arguments))
        .map_err(|_| invalid("Argumentos inválidos: confira os campos e os tipos no esquema da ferramenta."))
}

pub(crate) fn limit(asked: Option<usize>, default: usize, max: usize) -> Result<usize, Refusal> {
    match asked.unwrap_or(default) {
        limit if (1..=max).contains(&limit) => Ok(limit),
        _ => Err(invalid(format!("O campo limit precisa ficar entre 1 e {max}."))),
    }
}

pub(crate) fn question(text: &str) -> Result<(), Refusal> {
    if text.chars().count() > MAX_QUESTION_CHARS {
        return Err(invalid(format!("A pergunta passa de {MAX_QUESTION_CHARS} caracteres.")));
    }
    Ok(())
}

pub(crate) fn body(text: &str) -> Result<(), Refusal> {
    if text.chars().count() > MAX_BODY_CHARS {
        return Err(invalid(format!("O corpo passa de {MAX_BODY_CHARS} caracteres.")));
    }
    Ok(())
}

pub(crate) fn tags(tags: &[String]) -> Result<Vec<&str>, Refusal> {
    if tags.len() > MAX_TAGS {
        return Err(invalid(format!("A nota aceita no máximo {MAX_TAGS} tags.")));
    }
    Ok(tags.iter().map(String::as_str).collect())
}

pub(crate) fn batch(cards: &[Value]) -> Result<(), Refusal> {
    if cards.len() > MAX_BATCH {
        return Err(invalid(format!("O lote passa de {MAX_BATCH} cards.")));
    }
    Ok(())
}
