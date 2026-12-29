use std::str::FromStr;

use kernel::{AnnotationId, Cfi, Sha256};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::messages::is_web_url;

const MAX_CFI: usize = 4096;
const MAX_CONTEXT: usize = 512;
const MAX_CHAPTER: usize = 1000;
const MAX_LABEL: usize = 1000;
const MAX_TARGET: usize = 2048;
const MAX_TOC: usize = 2000;
const MAX_MARKS: usize = 20_000;
const MAX_HITS: usize = 500;
const MAX_SECTIONS: usize = 10_000;
const MAX_SECTION_TEXT: usize = 32 * 1024 * 1024;
const MAX_KEY: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkStyle {
    Yellow,
    Green,
    Blue,
    Pink,
    Underline,
    Bookmark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkAction {
    Yellow,
    Green,
    Blue,
    Pink,
    Underline,
    Note,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckMark {
    pub id: String,
    pub cfi: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownMark {
    pub id: String,
    pub cfi: String,
    pub style: MarkStyle,
    pub note: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub scrolled: bool,
    // In pixels.
    pub width: u16,
    // Percent of the letter; zero keeps what the book asks for.
    pub spacing: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ReaderCommand {
    Open {
        book_id: String,
        url: String,
        position: Option<String>,
        text_size: u16,
        layout: Layout,
        read_only: bool,
    },
    Check {
        book_id: String,
        marks: Vec<CheckMark>,
    },
    SectionTexts {
        book_id: String,
    },
    Locate {
        book_id: String,
        id: String,
        section: usize,
        start: usize,
        end: usize,
    },
    ShowMarks {
        book_id: String,
        marks: Vec<ShownMark>,
    },
    GoTo {
        book_id: String,
        target: String,
        select: bool,
    },
    Turn {
        book_id: String,
        forward: bool,
    },
    SetTextSize {
        book_id: String,
        percent: u16,
    },
    SetLayout {
        book_id: String,
        layout: Layout,
    },
    Search {
        book_id: String,
        query: String,
        sequence: u64,
    },
    CancelSearch {
        book_id: String,
    },
    ClearSearch {
        book_id: String,
    },
    Focus {
        book_id: String,
    },
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageAnchor {
    pub cfi: String,
    pub quote: String,
    pub before: String,
    pub after: String,
    pub chapter: String,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TocEntry {
    pub label: String,
    pub target: String,
    pub depth: u8,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckedMark {
    pub id: String,
    pub text: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hit {
    pub cfi: String,
    pub before: String,
    pub found: String,
    pub after: String,
}

#[derive(Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ReaderMessage {
    Ready {},
    Opened {
        book_id: String,
        toc: Vec<TocEntry>,
    },
    OpenFailed {
        book_id: String,
    },
    Relocated {
        book_id: String,
        page: PageAnchor,
        fraction: f64,
        moved: bool,
        bookmarks: Vec<String>,
    },
    Checked {
        book_id: String,
        marks: Vec<CheckedMark>,
    },
    Sections {
        book_id: String,
        texts: Vec<String>,
    },
    Located {
        book_id: String,
        id: String,
        cfi: Option<String>,
    },
    Ordered {
        book_id: String,
        ids: Vec<String>,
    },
    Mark {
        book_id: String,
        anchor: PageAnchor,
        style: MarkStyle,
        note: bool,
    },
    MarkCommand {
        book_id: String,
        id: String,
        action: MarkAction,
    },
    SearchResults {
        book_id: String,
        sequence: u64,
        chapter: String,
        hits: Vec<Hit>,
    },
    SearchProgress {
        book_id: String,
        sequence: u64,
        percent: u8,
    },
    SearchDone {
        book_id: String,
        sequence: u64,
        truncated: bool,
    },
    External {
        book_id: String,
        url: String,
    },
    Key {
        key: String,
        ctrl: bool,
        shift: bool,
    },
}

impl ReaderMessage {
    pub fn book_id(&self) -> Option<&str> {
        match self {
            Self::Ready {} | Self::Key { .. } => None,
            Self::Opened { book_id, .. }
            | Self::OpenFailed { book_id }
            | Self::Relocated { book_id, .. }
            | Self::Checked { book_id, .. }
            | Self::Sections { book_id, .. }
            | Self::Located { book_id, .. }
            | Self::Ordered { book_id, .. }
            | Self::Mark { book_id, .. }
            | Self::MarkCommand { book_id, .. }
            | Self::SearchResults { book_id, .. }
            | Self::SearchProgress { book_id, .. }
            | Self::SearchDone { book_id, .. }
            | Self::External { book_id, .. } => Some(book_id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invalid;

pub fn parse(value: Value) -> Result<ReaderMessage, Invalid> {
    let message: ReaderMessage = serde_json::from_value(value).map_err(|_| Invalid)?;
    let book = message.book_id().is_none_or(|id| Sha256::from_str(id).is_ok());
    (book && valid(&message)).then_some(message).ok_or(Invalid)
}

fn cfi(text: &str) -> bool {
    text.len() <= MAX_CFI && !text.chars().any(char::is_control) && Cfi::from_str(text).is_ok()
}

fn id(text: &str) -> bool {
    AnnotationId::from_str(text).is_ok()
}

fn within(text: &str, chars: usize) -> bool {
    text.len() <= chars * 4 && text.chars().count() <= chars
}

fn anchor(anchor: &PageAnchor) -> bool {
    cfi(&anchor.cfi)
        && within(&anchor.quote, reading::MAX_QUOTE_CHARS)
        && within(&anchor.before, MAX_CONTEXT)
        && within(&anchor.after, MAX_CONTEXT)
        && within(&anchor.chapter, MAX_CHAPTER)
}

fn valid(message: &ReaderMessage) -> bool {
    match message {
        ReaderMessage::Ready {} | ReaderMessage::OpenFailed { .. } | ReaderMessage::SearchDone { .. } => true,
        ReaderMessage::Opened { toc, .. } => {
            toc.len() <= MAX_TOC
                && toc
                    .iter()
                    .all(|entry| within(&entry.label, MAX_LABEL) && within(&entry.target, MAX_TARGET))
        }
        ReaderMessage::Relocated {
            page,
            fraction,
            bookmarks,
            ..
        } => {
            anchor(page)
                && (0.0..=1.0).contains(fraction)
                && bookmarks.len() <= MAX_MARKS
                && bookmarks.iter().all(|one| id(one))
        }
        ReaderMessage::Checked { marks, .. } => {
            marks.len() <= MAX_MARKS
                && marks
                    .iter()
                    .all(|mark| id(&mark.id) && mark.text.as_ref().is_none_or(|text| text.len() <= MAX_SECTION_TEXT))
        }
        ReaderMessage::Sections { texts, .. } => {
            texts.len() <= MAX_SECTIONS && texts.iter().map(String::len).sum::<usize>() <= MAX_SECTION_TEXT
        }
        ReaderMessage::Located {
            id: mark, cfi: found, ..
        } => id(mark) && found.as_deref().is_none_or(cfi),
        ReaderMessage::Ordered { ids, .. } => ids.len() <= MAX_MARKS && ids.iter().all(|one| id(one)),
        ReaderMessage::Mark {
            anchor: found, style, ..
        } => anchor(found) && *style != MarkStyle::Bookmark,
        ReaderMessage::MarkCommand { id: mark, .. } => id(mark),
        ReaderMessage::SearchResults { chapter, hits, .. } => {
            within(chapter, MAX_CHAPTER)
                && hits.len() <= MAX_HITS
                && hits.iter().all(|hit| {
                    cfi(&hit.cfi)
                        && within(&hit.before, MAX_CONTEXT)
                        && within(&hit.found, MAX_CONTEXT)
                        && within(&hit.after, MAX_CONTEXT)
                })
        }
        ReaderMessage::SearchProgress { percent, .. } => *percent <= 100,
        ReaderMessage::External { url, .. } => is_web_url(url),
        ReaderMessage::Key { key, .. } => key.len() <= MAX_KEY,
    }
}
