use kernel::{Cfi, Sha256, SpaceId};
use time::OffsetDateTime;

use crate::Text;

pub const MAX_BOOK_BYTES: usize = 200 * 1024 * 1024;
pub const UNTITLED: &str = "Livro sem título";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverType {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl CoverType {
    // SVG is left out on purpose: it can carry script.
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some(Self::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(Self::Gif),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(Self::Webp),
            _ => None,
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }

    pub fn from_media_type(text: &str) -> Option<Self> {
        [Self::Png, Self::Jpeg, Self::Gif, Self::Webp]
            .into_iter()
            .find(|kind| kind.media_type() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cover {
    pub sha256: Sha256,
    pub kind: CoverType,
}

// Shared by every study that holds the same file: nothing here may depend on who added it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Book {
    pub sha256: Sha256,
    pub size: u64,
    pub title: Option<Text>,
    pub authors: Vec<Text>,
    pub language: Option<String>,
    pub cover: Option<Cover>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudyBook {
    pub space: SpaceId,
    pub book: Sha256,
    pub fallback_title: Text,
    pub position: Option<Cfi>,
    pub added_at: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleSource {
    Metadata,
    FileName,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfBook {
    pub book: Book,
    pub study: StudyBook,
}

impl ShelfBook {
    pub fn title(&self) -> &Text {
        self.book.title.as_ref().unwrap_or(&self.study.fallback_title)
    }

    pub fn title_source(&self) -> TitleSource {
        match &self.book.title {
            Some(_) => TitleSource::Metadata,
            None if self.study.fallback_title.as_str() == UNTITLED => TitleSource::Default,
            None => TitleSource::FileName,
        }
    }
}
