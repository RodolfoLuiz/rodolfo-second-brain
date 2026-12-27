use std::collections::HashSet;

pub const MAX_TERMS: usize = 64;

// The words of a question, as plain text: whoever searches must quote them so that none is read as syntax.
pub fn terms(question: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    question
        .split(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '’' | 'ʼ'))
        .filter(|term| term.chars().any(char::is_alphanumeric))
        .filter(|term| seen.insert(term.to_lowercase()))
        .take(MAX_TERMS)
        .map(str::to_owned)
        .collect()
}
