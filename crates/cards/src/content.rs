use std::collections::BTreeSet;
use std::fmt;

use crate::{CardError, Face};

#[derive(Clone, PartialEq, Eq)]
pub enum CardContent {
    Basic { front: String, back: String },
    Reversible { front: String, back: String },
    Cloze { text: String },
}

impl fmt::Debug for CardContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Basic { .. } => "Basic(..)",
            Self::Reversible { .. } => "Reversible(..)",
            Self::Cloze { .. } => "Cloze(..)",
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Prompt {
    pub question: String,
    pub answer: String,
}

impl fmt::Debug for Prompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Prompt(..)")
    }
}

impl CardContent {
    pub fn validate(&self) -> Result<(), CardError> {
        match self {
            Self::Basic { front, back } | Self::Reversible { front, back } => {
                if front.trim().is_empty() {
                    return Err(CardError::EmptyFront);
                }
                if back.trim().is_empty() {
                    return Err(CardError::EmptyBack);
                }
                Ok(())
            }
            Self::Cloze { text } => match parse(text)? {
                pieces if pieces.iter().any(Piece::is_deletion) => Ok(()),
                _ => Err(CardError::NoCloze),
            },
        }
    }

    pub fn faces(&self) -> Vec<Face> {
        match self {
            Self::Basic { .. } => vec![Face::Forward],
            Self::Reversible { .. } => vec![Face::Forward, Face::Reverse],
            Self::Cloze { text } => {
                let numbers: BTreeSet<u16> = parse(text)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|piece| match piece {
                        Piece::Deletion { number, .. } => Some(*number),
                        Piece::Text(_) => None,
                    })
                    .collect();
                numbers.into_iter().map(Face::Cloze).collect()
            }
        }
    }

    // The questions the card asks, one per face; a cloze hint does not make a question new.
    pub(crate) fn asked(&self) -> Vec<String> {
        match self {
            Self::Basic { front, .. } => vec![front.clone()],
            Self::Reversible { front, back } => vec![front.clone(), back.clone()],
            Self::Cloze { text } => {
                let pieces = parse(text).unwrap_or_default();
                self.faces()
                    .into_iter()
                    .filter_map(|face| match face {
                        Face::Cloze(hidden) => Some(blanked(&pieces, hidden)),
                        _ => None,
                    })
                    .collect()
            }
        }
    }

    pub fn prompt(&self, face: Face) -> Option<Prompt> {
        if !self.faces().contains(&face) {
            return None;
        }
        let prompt = |question: &str, answer: &str| Prompt {
            question: question.to_owned(),
            answer: answer.to_owned(),
        };
        match (self, face) {
            (Self::Basic { front, back } | Self::Reversible { front, back }, Face::Forward) => {
                Some(prompt(front, back))
            }
            (Self::Reversible { front, back }, Face::Reverse) => Some(prompt(back, front)),
            (Self::Cloze { text }, Face::Cloze(hidden)) => {
                let pieces = parse(text).ok()?;
                Some(Prompt {
                    question: render(&pieces, Some(hidden)),
                    answer: render(&pieces, None),
                })
            }
            _ => None,
        }
    }
}

enum Piece<'a> {
    Text(&'a str),
    Deletion {
        number: u16,
        answer: &'a str,
        hint: Option<&'a str>,
    },
}

impl Piece<'_> {
    fn is_deletion(&self) -> bool {
        matches!(self, Self::Deletion { .. })
    }
}

fn render(pieces: &[Piece<'_>], hidden: Option<u16>) -> String {
    pieces
        .iter()
        .map(|piece| match *piece {
            Piece::Text(text) => text.to_owned(),
            Piece::Deletion { number, hint, .. } if Some(number) == hidden => {
                format!("[{}]", hint.unwrap_or("..."))
            }
            Piece::Deletion { answer, .. } => answer.to_owned(),
        })
        .collect()
}

fn blanked(pieces: &[Piece<'_>], hidden: u16) -> String {
    pieces
        .iter()
        .map(|piece| match *piece {
            Piece::Text(text) => text,
            Piece::Deletion { number, .. } if number == hidden => "[...]",
            Piece::Deletion { answer, .. } => answer,
        })
        .collect()
}

fn opening(text: &str) -> Option<usize> {
    text.match_indices("{{c")
        .find(|(start, _)| text[start + 3..].starts_with(|next: char| next.is_ascii_digit()))
        .map(|(start, _)| start)
}

fn parse(mut text: &str) -> Result<Vec<Piece<'_>>, CardError> {
    let mut pieces = Vec::new();
    while let Some(start) = opening(text) {
        pieces.push(Piece::Text(&text[..start]));
        let body = &text[start + 3..];
        let (number, body) = body.split_once("::").ok_or(CardError::InvalidCloze)?;
        let number: u16 = number.parse().map_err(|_| CardError::InvalidCloze)?;
        let end = closing(body).ok_or(CardError::InvalidCloze)?;
        let inner = &body[..end];
        let (answer, hint) = match inner.split_once("::") {
            Some((answer, hint)) => (answer, Some(hint)),
            None => (inner, None),
        };
        if number == 0 || answer.trim().is_empty() || opening(inner).is_some() {
            return Err(CardError::InvalidCloze);
        }
        pieces.push(Piece::Deletion { number, answer, hint });
        text = &body[end + 2..];
    }
    pieces.push(Piece::Text(text));
    Ok(pieces)
}

// Braces are counted so that LaTeX inside a deletion does not close it.
fn closing(body: &str) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, byte) in body.bytes().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' if depth > 0 => depth -= 1,
            b'}' if body[at..].starts_with("}}") => return Some(at),
            _ => {}
        }
    }
    None
}
