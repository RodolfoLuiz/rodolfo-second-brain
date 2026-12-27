use std::ops::Range;

use crate::Anchor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    pub section: usize,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    Found(Passage),
    Ambiguous(Vec<Passage>),
    Missing,
}

// Below this lead, in characters, a partial context match does not tell repetitions apart.
const MIN_LEAD: usize = 8;

// Offsets are bytes of the original text; callers in UTF-16 must convert them.
pub fn locate(sections: &[&str], anchor: &Anchor) -> Location {
    let quote = collapse(anchor.quote());
    let quote = quote.trim();
    let Some(first) = quote.chars().next() else {
        return Location::Missing;
    };
    let before = collapse(anchor.before());
    let before = before.trim_end();
    let after = collapse(anchor.after());
    let after = after.trim_start();

    let mut passages = Vec::new();
    let mut scores = Vec::new();
    for (section, original) in sections.iter().enumerate() {
        let folded = Folded::new(original);
        let mut from = 0;
        while let Some(found) = folded.text[from..].find(quote) {
            let start = from + found;
            let end = start + quote.len();
            let preceding = folded.text[..start].trim_end();
            let following = folded.text[end..].trim_start();
            let score =
                common(preceding.chars().rev(), before.chars().rev()) + common(following.chars(), after.chars());
            passages.push(Passage {
                section,
                range: folded.origins[start]..folded.origins[end - 1] + 1,
            });
            scores.push(score);
            from = start + first.len_utf8();
        }
    }
    choose(passages, &scores, before.chars().count() + after.chars().count())
}

pub fn quote_matches(text: &str, anchor: &Anchor) -> bool {
    let quote = collapse(anchor.quote());
    !quote.trim().is_empty() && collapse(text).trim() == quote.trim()
}

fn choose(mut passages: Vec<Passage>, scores: &[usize], full: usize) -> Location {
    if passages.len() < 2 {
        return passages.pop().map_or(Location::Missing, Location::Found);
    }
    let best = scores.iter().copied().max().unwrap_or_default();
    let second = {
        let mut ordered = scores.to_vec();
        ordered.sort_unstable_by(|one, other| other.cmp(one));
        ordered[1]
    };
    let complete = full > 0 && best == full && second < full;
    let winner = scores.iter().position(|score| *score == best);
    match winner {
        Some(index) if complete || best - second >= MIN_LEAD => Location::Found(passages.swap_remove(index)),
        _ => Location::Ambiguous(passages),
    }
}

fn common(one: impl Iterator<Item = char>, other: impl Iterator<Item = char>) -> usize {
    one.zip(other).take_while(|(a, b)| a == b).count()
}

fn collapse(text: &str) -> String {
    Folded::new(text).text
}

// Whitespace runs become one space; `origins` maps each byte of `text` back to the original.
struct Folded {
    text: String,
    origins: Vec<usize>,
}

impl Folded {
    fn new(original: &str) -> Self {
        let mut text = String::with_capacity(original.len());
        let mut origins = Vec::with_capacity(original.len());
        let mut spaced = false;
        for (offset, character) in original.char_indices() {
            if character.is_whitespace() {
                if !spaced {
                    text.push(' ');
                    origins.push(offset);
                }
                spaced = true;
            } else {
                text.push(character);
                origins.extend(offset..offset + character.len_utf8());
                spaced = false;
            }
        }
        Self { text, origins }
    }
}
