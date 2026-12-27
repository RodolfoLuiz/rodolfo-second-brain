use std::collections::BTreeSet;

use kernel::Sha256;
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::digest;

pub const FORMAT: &str = "rodolfo-second-brain-backup";
pub const FORMAT_VERSION: u32 = 1;
pub(crate) const MAX_MANIFEST_BYTES: u64 = 32 << 20;
const MAX_DATABASE_BYTES: u64 = 64 << 30;
const MAX_BLOB_BYTES: u64 = 1 << 30;
const MAX_VERSION_CHARS: usize = 64;
const CHECKSUM: &str = "checksum";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileEntry {
    pub sha256: Sha256,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub app_version: String,
    pub schema_version: u32,
    pub created_at: OffsetDateTime,
    pub database: FileEntry,
    pub blobs: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("o manifesto do backup é grande demais")]
    TooLarge,
    #[error("o manifesto do backup está mal formado")]
    Malformed,
    #[error("o manifesto do backup foi alterado ou corrompido")]
    Checksum,
    #[error(
        "o backup usa o formato {found}, mais novo que o deste programa ({FORMAT_VERSION}); atualize o app para \
         restaurá-lo"
    )]
    NewerFormat { found: u64 },
    #[error("o manifesto do backup tem um valor inválido em {0}")]
    Invalid(&'static str),
}

impl Manifest {
    pub fn encode(&self) -> Vec<u8> {
        let entry = |file: &FileEntry| json!({"sha256": file.sha256.to_string(), "size": file.size});
        let mut value = json!({
            "format": FORMAT,
            "format_version": FORMAT_VERSION,
            "app_version": self.app_version,
            "schema_version": self.schema_version,
            "created_at": self.created_at.format(&Rfc3339).unwrap_or_default(),
            "database": entry(&self.database),
            "blobs": self.blobs.iter().map(entry).collect::<Vec<_>>(),
        });
        value[CHECKSUM] = Value::String(checksum(&value));
        format!("{value:#}\n").into_bytes()
    }

    // The manifest of a restore is untrusted input: every value is checked before use.
    pub fn decode(bytes: &[u8]) -> Result<Self, ManifestError> {
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(ManifestError::TooLarge);
        }
        let Ok(Value::Object(mut object)) = serde_json::from_slice(bytes) else {
            return Err(ManifestError::Malformed);
        };
        if object.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(ManifestError::Invalid("format"));
        }
        match object.get("format_version").and_then(Value::as_u64) {
            Some(found) if found > u64::from(FORMAT_VERSION) => return Err(ManifestError::NewerFormat { found }),
            Some(found) if found == u64::from(FORMAT_VERSION) => {}
            _ => return Err(ManifestError::Invalid("format_version")),
        }
        let sum = object.remove(CHECKSUM);
        let object = Value::Object(object);
        if sum.as_ref().and_then(Value::as_str) != Some(checksum(&object).as_str()) {
            return Err(ManifestError::Checksum);
        }
        parse(object.as_object().ok_or(ManifestError::Malformed)?)
    }
}

// Covers every field, known or not, in the sorted order serde_json keeps.
fn checksum(value: &Value) -> String {
    digest(&value.to_string().into_bytes())
        .map(|sum| sum.to_string())
        .unwrap_or_default()
}

fn parse(object: &Map<String, Value>) -> Result<Manifest, ManifestError> {
    let text = |key| {
        object
            .get(key)
            .and_then(Value::as_str)
            .ok_or(ManifestError::Invalid(key))
    };
    let app_version = text("app_version")?;
    let chars = app_version.chars().count();
    if !(1..=MAX_VERSION_CHARS).contains(&chars) || app_version.chars().any(char::is_control) {
        return Err(ManifestError::Invalid("app_version"));
    }
    let schema_version = object
        .get("schema_version")
        .and_then(Value::as_u64)
        .and_then(|version| u32::try_from(version).ok())
        .filter(|version| *version > 0)
        .ok_or(ManifestError::Invalid("schema_version"))?;
    let created_at =
        OffsetDateTime::parse(text("created_at")?, &Rfc3339).map_err(|_| ManifestError::Invalid("created_at"))?;
    let database = file(object.get("database"), 1, MAX_DATABASE_BYTES).ok_or(ManifestError::Invalid("database"))?;
    let listed = object
        .get("blobs")
        .and_then(Value::as_array)
        .ok_or(ManifestError::Invalid("blobs"))?;
    let mut seen = BTreeSet::new();
    let mut blobs = Vec::with_capacity(listed.len());
    for one in listed {
        let blob = file(Some(one), 0, MAX_BLOB_BYTES).filter(|blob| seen.insert(blob.sha256));
        blobs.push(blob.ok_or(ManifestError::Invalid("blobs"))?);
    }
    Ok(Manifest {
        app_version: app_version.to_owned(),
        schema_version,
        created_at,
        database,
        blobs,
    })
}

fn file(value: Option<&Value>, smallest: u64, largest: u64) -> Option<FileEntry> {
    let text = value?.get("sha256")?.as_str()?;
    let sha256: Sha256 = text.parse().ok()?;
    let size = value?.get("size")?.as_u64()?;
    let canonical = sha256.to_string() == text;
    (canonical && (smallest..=largest).contains(&size)).then_some(FileEntry { sha256, size })
}
