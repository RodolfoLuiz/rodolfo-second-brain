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

// Portuguese, English and French: words that say little about what is asked.
const COMMON: &str = "o a os as um uma de do da dos das em no na nos nas num numa por pelo pela para com sem e é ou que \
    qual quais quando como onde se ao aos à às meu minha sobre foi ser são está isso esse essa este esta \
    the an of in on at to for and or is are was be what which how why when where with does did this that it its my \
    about le la les un une des du d et est est-ce qu qui quoi dans sur pour avec sans au aux ce cette ces il elle \
    je comment pourquoi quand où l c s j n m t ne pas son sa ses";

fn common(word: &str) -> bool {
    let bare = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    COMMON.split_whitespace().any(|one| one == bare)
}

// The question as it is when it has no other words.
pub fn without_common_words(question: &str) -> String {
    let kept: Vec<String> = terms(question).into_iter().filter(|word| !common(word)).collect();
    if kept.is_empty() {
        question.to_owned()
    } else {
        kept.join(" ")
    }
}
