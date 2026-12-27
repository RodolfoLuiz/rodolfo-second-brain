use std::fmt;
use std::str::FromStr;

use uuid::{Builder, Uuid, Variant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("identificador mal formado")]
    Malformed,
    #[error("identificador não é um UUIDv7")]
    NotVersion7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UuidV7(Uuid);

impl UuidV7 {
    pub fn from_parts(unix_millis: u64, random: [u8; 10]) -> Self {
        Self(Builder::from_unix_timestamp_millis(unix_millis, &random).into_uuid())
    }
}

impl TryFrom<Uuid> for UuidV7 {
    type Error = IdError;

    fn try_from(value: Uuid) -> Result<Self, IdError> {
        let v7 = value.get_version_num() == 7 && value.get_variant() == Variant::RFC4122;
        v7.then_some(Self(value)).ok_or(IdError::NotVersion7)
    }
}

impl FromStr for UuidV7 {
    type Err = IdError;

    fn from_str(text: &str) -> Result<Self, IdError> {
        let hyphenated = text.len() == uuid::fmt::Hyphenated::LENGTH;
        let value = hyphenated.then(|| Uuid::try_parse(text).ok()).flatten();
        value.ok_or(IdError::Malformed)?.try_into()
    }
}

impl fmt::Display for UuidV7 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.0.as_hyphenated(), f)
    }
}

pub trait IdGenerator: Send + Sync {
    fn next_id(&self) -> UuidV7;
}

macro_rules! typed_id {
    ($($name:ident),+) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(UuidV7);

        impl From<UuidV7> for $name {
            fn from(value: UuidV7) -> Self {
                Self(value)
            }
        }

        impl FromStr for $name {
            type Err = IdError;

            fn from_str(text: &str) -> Result<Self, IdError> {
                text.parse().map(Self)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }
    )+};
}

typed_id!(
    SpaceId,
    NoteId,
    ClassId,
    RepoId,
    AttachmentId,
    TemplateId,
    AnnotationId,
    CardId,
    ReviewId,
    DraftId,
    SyncRunId,
    SyncItemId,
    JobId,
    ChunkId,
    NodeId
);
