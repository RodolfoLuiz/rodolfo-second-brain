use std::fs::File;
use std::io::Read;
use std::path::Path;

use kernel::{BlobError, SpaceId};
use reading::{EpubError, MAX_BOOK_BYTES, Reading, ReadingError};

use crate::wording::reading_message;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Added,
    Repeated,
    Refused { code: &'static str, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub file: String,
    pub outcome: Outcome,
}

impl Imported {
    pub fn message(&self) -> String {
        match &self.outcome {
            Outcome::Added => "Adicionado.".to_owned(),
            Outcome::Repeated => "Este livro já estava neste estudo.".to_owned(),
            Outcome::Refused { reason, .. } => reason.clone(),
        }
    }
}

fn refused(error: &ReadingError) -> Outcome {
    let code = match error {
        ReadingError::Epub(EpubError::Drm(_)) => "drm",
        ReadingError::Epub(EpubError::Corrupt) => "corrupt",
        ReadingError::Epub(EpubError::NotEpub) => "not_epub",
        ReadingError::Epub(EpubError::FileTooLarge) => "too_large",
        ReadingError::Epub(_) => "unsafe",
        ReadingError::SpaceArchived => "space_archived",
        ReadingError::Blob(BlobError::Storage(_)) => "blob",
        _ => "storage",
    };
    Outcome::Refused {
        code,
        reason: reading_message(error),
    }
}

// The size is checked before reading, and again while reading in case the file grows.
fn read(path: &Path) -> Result<Vec<u8>, Outcome> {
    let unreadable = |_| Outcome::Refused {
        code: "unreadable",
        reason: "Não foi possível ler o arquivo.".to_owned(),
    };
    let too_large = || refused(&ReadingError::Epub(EpubError::FileTooLarge));
    let file = File::open(path).map_err(unreadable)?;
    let size = file.metadata().map_err(unreadable)?.len();
    if size > MAX_BOOK_BYTES as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or_default());
    file.take(MAX_BOOK_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > MAX_BOOK_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

pub fn import(reading: &Reading<'_>, space: SpaceId, path: &Path) -> Imported {
    let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let outcome = read(path).map_or_else(
        |refusal| refusal,
        |bytes| {
            let added = reading.shelf(space).and_then(|shelf| {
                let book = reading.add(space, &file, &bytes)?;
                Ok(shelf.iter().any(|held| held.book.sha256 == book.book.sha256))
            });
            match added {
                Ok(true) => Outcome::Repeated,
                Ok(false) => Outcome::Added,
                Err(error) => refused(&error),
            }
        },
    );
    Imported { file, outcome }
}
