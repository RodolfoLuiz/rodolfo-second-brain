use kernel::{AnnotationId, Cfi, ClassId, Sha256, SourceRef, SpaceId};
use time::OffsetDateTime;

use crate::Text;
use crate::text::line;

pub const CONTEXT_CHARS: usize = 64;
pub const MAX_QUOTE_CHARS: usize = 20_000;
const MAX_CHAPTER_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Yellow,
    Green,
    Blue,
    Pink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Highlight(Color),
    Underline,
    Bookmark,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    cfi: Cfi,
    quote: Text,
    before: Text,
    after: Text,
    chapter: Text,
}

impl Anchor {
    pub fn new(cfi: Cfi, quote: &str, before: &str, after: &str, chapter: &str) -> Self {
        let skipped = before.chars().count().saturating_sub(CONTEXT_CHARS);
        Self {
            cfi,
            quote: Text::new(quote),
            before: Text::new(before.chars().skip(skipped).collect::<String>()),
            after: Text::new(after.chars().take(CONTEXT_CHARS).collect::<String>()),
            chapter: Text::new(line(chapter, MAX_CHAPTER_CHARS).unwrap_or_default()),
        }
    }

    pub fn cfi(&self) -> &Cfi {
        &self.cfi
    }

    pub fn quote(&self) -> &str {
        self.quote.as_str()
    }

    pub fn before(&self) -> &str {
        self.before.as_str()
    }

    pub fn after(&self) -> &str {
        self.after.as_str()
    }

    pub fn chapter(&self) -> &str {
        self.chapter.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    pub id: AnnotationId,
    pub space: SpaceId,
    pub book: Sha256,
    pub mark: Mark,
    pub anchor: Anchor,
    pub note: Option<Text>,
    pub class: Option<ClassId>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub revision: u64,
}

impl Annotation {
    pub fn source(&self) -> SourceRef {
        SourceRef::epub_excerpt(self.book, self.anchor.cfi.clone())
    }
}
