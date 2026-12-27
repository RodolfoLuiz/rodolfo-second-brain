use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

use notes::{Entry, ExportTarget, TargetError};

use crate::blobs::replace;

#[derive(Debug, Clone)]
pub struct FolderTarget {
    root: PathBuf,
}

impl FolderTarget {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn components<'a>(&self, path: &'a str) -> Result<Vec<&'a str>, TargetError> {
        let parts: Vec<&str> = path.split('/').collect();
        let safe = |part: &&str| !matches!(*part, "" | "." | "..") && !part.contains(['\\', ':', '\0']);
        parts.iter().all(safe).then_some(parts).ok_or(TargetError::InvalidPath)
    }

    fn resolve(&self, path: &str) -> Result<PathBuf, TargetError> {
        let mut full = self.root.clone();
        full.extend(self.components(path)?);
        Ok(full)
    }
}

impl ExportTarget for FolderTarget {
    fn probe(&self, path: &str) -> Result<Entry, TargetError> {
        let parts = self.components(path)?;
        let mut current = self.root.clone();
        for (index, part) in parts.iter().enumerate() {
            if current.exists() && !current.is_dir() {
                return Ok(Entry::Blocked);
            }
            current.push(part);
            if index + 1 == parts.len() {
                break;
            }
        }
        match fs::symlink_metadata(&current) {
            Ok(found) if found.is_dir() => Ok(Entry::Blocked),
            Ok(_) => Ok(Entry::File),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Entry::Absent),
            Err(error) => Err(failed(error)),
        }
    }

    fn write(&self, path: &str, bytes: &[u8], overwrite: bool) -> Result<(), TargetError> {
        let full = self.resolve(path)?;
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(failed)?;
        }
        if overwrite {
            return replace(&full, bytes).map_err(failed);
        }
        let mut file = File::create_new(&full).map_err(failed)?;
        file.write_all(bytes).map_err(|error| {
            let _ = fs::remove_file(&full);
            failed(error)
        })
    }
}

fn failed(error: io::Error) -> TargetError {
    match error.kind() {
        ErrorKind::AlreadyExists => TargetError::AlreadyExists,
        _ => TargetError::Io(error.to_string()),
    }
}
