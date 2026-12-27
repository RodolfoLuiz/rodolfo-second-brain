use std::collections::HashSet;
use std::fmt;

use cards::{CardContent, normalize};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::ProviderError;

pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;
pub const MAX_GENERATED_CARDS: usize = 50;
pub const MAX_CONCEPTS: usize = 20;
pub const MAX_CONCEPT_CHARS: usize = 80;

#[derive(Clone, PartialEq, Eq)]
pub struct Concept(String);

impl Concept {
    pub fn name(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Concept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Concept(***)")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardsResponse {
    cards: Vec<WireCard>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum WireCard {
    Basic { front: String, back: String },
    Reversible { front: String, back: String },
    Cloze { text: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConceptsResponse {
    concepts: Vec<String>,
}

fn decode<T: DeserializeOwned>(response: &[u8]) -> Result<T, ProviderError> {
    if response.len() > MAX_RESPONSE_BYTES {
        return Err(ProviderError::TooLarge);
    }
    let value: Value = serde_json::from_slice(response).map_err(|_| ProviderError::InvalidResponse)?;
    serde_json::from_value(value).map_err(|_| ProviderError::OffSchema)
}

pub fn decode_cards(response: &[u8]) -> Result<Vec<CardContent>, ProviderError> {
    let CardsResponse { cards } = decode(response)?;
    if cards.len() > MAX_GENERATED_CARDS {
        return Err(ProviderError::TooLarge);
    }
    Ok(cards
        .into_iter()
        .map(|card| match card {
            WireCard::Basic { front, back } => CardContent::Basic { front, back },
            WireCard::Reversible { front, back } => CardContent::Reversible { front, back },
            WireCard::Cloze { text } => CardContent::Cloze { text },
        })
        .collect())
}

pub fn decode_concepts(response: &[u8]) -> Result<Vec<Concept>, ProviderError> {
    let ConceptsResponse { concepts } = decode(response)?;
    if concepts.len() > MAX_CONCEPTS {
        return Err(ProviderError::TooLarge);
    }
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for name in concepts {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_CONCEPT_CHARS || name.chars().any(char::is_control) {
            return Err(ProviderError::OffSchema);
        }
        if seen.insert(normalize(name)) {
            found.push(Concept(name.to_owned()));
        }
    }
    Ok(found)
}
