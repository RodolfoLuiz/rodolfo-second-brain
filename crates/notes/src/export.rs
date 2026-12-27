use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use kernel::SpaceId;

use crate::markdown::scan;
use crate::{Attachment, Note, NoteError, Notes};

const IMAGES: &str = "imagens";
// NTFS allows 255 UTF-16 units; this leaves room for the suffix, the extension and the folder.
const MAX_NAME: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    Absent,
    File,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overwrite {
    Refuse,
    Confirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportReport {
    pub notes: usize,
    pub images: usize,
    pub documents: usize,
}

// A file composed outside this context, exported beside the notes.
#[derive(Clone, PartialEq, Eq)]
pub struct Document {
    pub folder: String,
    pub name: String,
    pub body: String,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Document({} bytes)", self.body.len())
    }
}

// Paths carry note titles, so `Debug` only counts them.
#[derive(Clone, PartialEq, Eq)]
pub struct Paths(pub Vec<String>);

impl fmt::Debug for Paths {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Paths({})", self.0.len())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TargetError {
    #[error("o arquivo já existe")]
    AlreadyExists,
    #[error("caminho de exportação inválido")]
    InvalidPath,
    #[error("falha ao gravar na pasta escolhida: {0}")]
    Io(String),
}

pub trait ExportTarget {
    fn probe(&self, path: &str) -> Result<Entry, TargetError>;
    fn write(&self, path: &str, bytes: &[u8], replace: bool) -> Result<(), TargetError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    #[error("a exportação substituiria {} arquivo(s); confirme para sobrescrever", .0.0.len())]
    WouldOverwrite(Paths),
    #[error("há uma pasta ou um arquivo no caminho de {} item(ns) da exportação", .0.0.len())]
    Blocked(Paths),
    #[error("a exportação não terminou ({cause}); {written} de {total} arquivo(s) gravado(s)")]
    Incomplete {
        path: Paths,
        written: usize,
        total: usize,
        cause: TargetError,
    },
    #[error("{0}")]
    Target(#[from] TargetError),
}

struct File {
    path: String,
    bytes: Vec<u8>,
}

impl Notes<'_> {
    pub fn export(
        &self,
        space: SpaceId,
        target: &dyn ExportTarget,
        overwrite: Overwrite,
    ) -> Result<ExportReport, NoteError> {
        self.export_with(space, target, overwrite, &[])
    }

    pub fn export_with(
        &self,
        space: SpaceId,
        target: &dyn ExportTarget,
        overwrite: Overwrite,
        documents: &[Document],
    ) -> Result<ExportReport, NoteError> {
        self.reach(space)?;
        let mut notes = self.ports.repository.in_space(space)?;
        notes.retain(|note| !note.is_trashed());
        let mut names = BTreeSet::new();
        let mut images = BTreeMap::new();
        let mut files = Vec::new();
        for note in &notes {
            let attachments = self.ports.repository.attachments(note.id)?;
            let body = self.relink(note, &attachments, &mut images)?;
            files.push(File {
                path: unique(&file_name(note.title.as_str()), &mut names),
                bytes: format!("{}{body}", front_matter(note)).into_bytes(),
            });
        }
        let report = ExportReport {
            notes: files.len(),
            images: images.len(),
            documents: documents.len(),
        };
        for document in documents {
            let folder = file_name(&document.folder);
            files.push(File {
                path: unique(&format!("{folder}/{}", file_name(&document.name)), &mut names),
                bytes: document.body.clone().into_bytes(),
            });
        }
        let images = images.into_iter().map(|(path, bytes)| File { path, bytes });
        write_all(target, &images.chain(files).collect::<Vec<_>>(), overwrite)?;
        Ok(report)
    }

    fn relink(
        &self,
        note: &Note,
        attachments: &[Attachment],
        images: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<String, NoteError> {
        let mut body = note.body.as_str().to_owned();
        for (range, hash) in scan(note.body.as_str()).images.into_iter().rev() {
            let Some(found) = attachments.iter().find(|one| one.sha256 == hash) else {
                continue;
            };
            let path = format!("{IMAGES}/{hash}.{}", found.media_type.extension());
            body.replace_range(range, &path);
            if let std::collections::btree_map::Entry::Vacant(free) = images.entry(path) {
                free.insert(self.ports.blobs.get(hash)?);
            }
        }
        Ok(body)
    }
}

fn write_all(target: &dyn ExportTarget, files: &[File], overwrite: Overwrite) -> Result<(), ExportError> {
    let replace = overwrite == Overwrite::Confirmed;
    let mut blocked = Vec::new();
    let mut existing = Vec::new();
    for file in files {
        match target.probe(&file.path)? {
            Entry::Absent => {}
            Entry::File => existing.push(file.path.clone()),
            Entry::Blocked => blocked.push(file.path.clone()),
        }
    }
    if !blocked.is_empty() {
        return Err(ExportError::Blocked(Paths(blocked)));
    }
    if !replace && !existing.is_empty() {
        return Err(ExportError::WouldOverwrite(Paths(existing)));
    }
    for (written, file) in files.iter().enumerate() {
        target
            .write(&file.path, &file.bytes, replace)
            .map_err(|error| match error {
                TargetError::AlreadyExists => ExportError::WouldOverwrite(Paths(vec![file.path.clone()])),
                cause => ExportError::Incomplete {
                    path: Paths(vec![file.path.clone()]),
                    written,
                    total: files.len(),
                    cause,
                },
            })?;
    }
    Ok(())
}

fn front_matter(note: &Note) -> String {
    if note.tags.is_empty() {
        return String::new();
    }
    let lines: String = note
        .tags
        .iter()
        .map(|tag| {
            let escaped = tag.as_str().replace('\\', "\\\\").replace('"', "\\\"");
            format!("  - \"{escaped}\"\n")
        })
        .collect();
    format!("---\ntags:\n{lines}---\n\n")
}

fn file_name(title: &str) -> String {
    let mut units = 0;
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .take_while(|c| {
            units += c.len_utf16();
            units <= MAX_NAME
        })
        .collect();
    let trimmed = cleaned.trim_end_matches(['.', ' ']).trim_start();
    if trimmed.is_empty() {
        "nota".to_owned()
    } else if is_device(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    let port = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    let numbered = port.is_some_and(|number| {
        let mut digits = number.chars();
        let digit = digits.next();
        digit.is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c)) && digits.next().is_none()
    });
    numbered || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
}

// Windows ignores case in file names.
fn unique(name: &str, taken: &mut BTreeSet<String>) -> String {
    let mut candidate = format!("{name}.md");
    let mut sequence = 1_u32;
    while !taken.insert(candidate.to_uppercase()) {
        sequence += 1;
        candidate = format!("{name} ({sequence}).md");
    }
    candidate
}
