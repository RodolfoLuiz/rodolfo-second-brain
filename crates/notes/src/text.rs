use std::fmt;

use crate::NoteError;

const MAX_TITLE: usize = 200;
const MAX_TAG: usize = 64;

pub(crate) fn fold(text: &str) -> String {
    // Uppercasing first folds pairs that lowercasing alone keeps apart, such as ß/SS.
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").to_uppercase().to_lowercase()
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Text(String);

impl Text {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Text(***)")
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Title {
    text: String,
    key: String,
}

impl Title {
    pub fn new(text: &str) -> Result<Self, NoteError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(NoteError::EmptyTitle);
        }
        // Brackets and pipes would make the title impossible to write inside a link.
        let reserved = |c: char| c.is_control() || matches!(c, '[' | ']' | '|');
        if text.chars().count() > MAX_TITLE || text.chars().any(reserved) {
            return Err(NoteError::InvalidTitle);
        }
        Ok(Self {
            text: text.to_owned(),
            key: fold(text),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

impl fmt::Debug for Title {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Title(***)")
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Tag {
    text: String,
    key: String,
}

impl Tag {
    pub fn new(text: &str) -> Result<Self, NoteError> {
        let words: Vec<&str> = text.trim().trim_start_matches('#').split_whitespace().collect();
        let text = words.join(" ");
        let valid =
            !text.is_empty() && text.chars().count() <= MAX_TAG && !text.chars().any(|c| c.is_control() || c == ',');
        if !valid {
            return Err(NoteError::InvalidTag);
        }
        let key = fold(&text);
        Ok(Self { text, key })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

impl fmt::Debug for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tag(***)")
    }
}
