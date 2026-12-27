use std::collections::HashSet;

pub const MAX_TERMS: usize = 64;

// The words of a question, as plain text: whoever searches must quote them so that none is read as syntax.
pub fn terms(question: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut words: Vec<String> = question
        .split(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '’' | 'ʼ'))
        .filter(|term| term.chars().any(char::is_alphanumeric))
        .filter(|term| seen.insert(term.to_lowercase()))
        .take(MAX_TERMS)
        .map(str::to_owned)
        .collect();
    let spelled: Vec<String> = words.iter().filter_map(|word| other_spelling(word)).collect();
    words.extend(spelled.into_iter().filter(|word| seen.insert(word.to_lowercase())));
    words.truncate(MAX_TERMS);
    words
}

// The full text index folds accents but not ligatures, which French text is written with or without.
fn other_spelling(word: &str) -> Option<String> {
    let pairs = [("œ", "oe"), ("Œ", "Oe"), ("æ", "ae"), ("Æ", "Ae")];
    let joined = pairs.iter().any(|(ligature, _)| word.contains(ligature));
    let other = pairs.iter().fold(word.to_owned(), |word, (ligature, letters)| {
        if joined {
            word.replace(ligature, letters)
        } else {
            word.replace(letters, ligature)
        }
    });
    (other != word).then_some(other)
}
