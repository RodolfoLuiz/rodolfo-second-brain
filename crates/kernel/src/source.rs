use std::fmt;
use std::str::FromStr;

use crate::{ClassId, NoteId, RepoId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("referência de origem inválida")]
pub struct SourceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sha256([u8; 32]);

impl Sha256 {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl FromStr for Sha256 {
    type Err = SourceError;

    fn from_str(text: &str) -> Result<Self, SourceError> {
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(SourceError);
        }
        let mut bytes = [0; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            let pair = &text[2 * index..2 * index + 2];
            *byte = u8::from_str_radix(pair, 16).map_err(|_| SourceError)?;
        }
        Ok(Self(bytes))
    }
}

impl fmt::Display for Sha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cfi(String);

impl Cfi {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Cfi {
    type Err = SourceError;

    fn from_str(text: &str) -> Result<Self, SourceError> {
        let body = text.strip_prefix("epubcfi(").and_then(|rest| rest.strip_suffix(')'));
        match body {
            Some(body) if !body.is_empty() => Ok(Self(text.to_owned())),
            _ => Err(SourceError),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SourceRef {
    Note { note: NoteId },
    EpubExcerpt { book: Sha256, cfi: Cfi },
    Class { class: ClassId },
    Repository { repo: RepoId, path: Option<RepoPath> },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoPath(String);

impl RepoPath {
    fn new(path: String) -> Result<Self, SourceError> {
        let relative = !path.is_empty() && !path.starts_with(['/', '\\']) && !path.chars().any(char::is_control);
        relative.then_some(Self(path)).ok_or(SourceError)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl SourceRef {
    pub fn note(note: NoteId) -> Self {
        Self::Note { note }
    }

    pub fn epub_excerpt(book: Sha256, cfi: Cfi) -> Self {
        Self::EpubExcerpt { book, cfi }
    }

    pub fn class(class: ClassId) -> Self {
        Self::Class { class }
    }

    pub fn repository(repo: RepoId, path: Option<String>) -> Result<Self, SourceError> {
        let path = path.map(RepoPath::new).transpose()?;
        Ok(Self::Repository { repo, path })
    }
}

impl FromStr for SourceRef {
    type Err = SourceError;

    fn from_str(text: &str) -> Result<Self, SourceError> {
        let (kind, rest) = text.split_once(':').ok_or(SourceError)?;
        match kind {
            "note" => rest.parse().map(Self::note).map_err(|_| SourceError),
            "class" => rest.parse().map(Self::class).map_err(|_| SourceError),
            "epub" => {
                let (book, cfi) = rest.split_once('#').ok_or(SourceError)?;
                Ok(Self::epub_excerpt(book.parse()?, cfi.parse()?))
            }
            "repo" => {
                let (repo, path) = match rest.split_once('/') {
                    Some((repo, path)) => (repo, Some(path.to_owned())),
                    None => (rest, None),
                };
                Self::repository(repo.parse().map_err(|_| SourceError)?, path)
            }
            _ => Err(SourceError),
        }
    }
}

impl fmt::Display for SourceRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Note { note } => write!(f, "note:{note}"),
            Self::EpubExcerpt { book, cfi } => write!(f, "epub:{book}#{}", cfi.as_str()),
            Self::Class { class } => write!(f, "class:{class}"),
            Self::Repository { repo, path: None } => write!(f, "repo:{repo}"),
            Self::Repository { repo, path: Some(path) } => write!(f, "repo:{repo}/{}", path.as_str()),
        }
    }
}
