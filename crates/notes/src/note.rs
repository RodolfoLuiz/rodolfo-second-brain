use kernel::{AttachmentId, NoteId, Sha256, SpaceId, TemplateId};
use time::OffsetDateTime;

use crate::{ImageType, Tag, Text, Title};

pub const TRASH_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    User,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub id: NoteId,
    pub space: SpaceId,
    pub title: Title,
    pub body: Text,
    pub tags: Vec<Tag>,
    pub author: Author,
    pub edited_by_user: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
    pub revision: u64,
}

impl Note {
    pub fn summary(&self) -> NoteSummary {
        NoteSummary {
            id: self.id,
            space: self.space,
            title: self.title.clone(),
        }
    }

    pub fn is_trashed(&self) -> bool {
        self.deleted_at.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSummary {
    pub id: NoteId,
    pub space: SpaceId,
    pub title: Title,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkTarget {
    pub note: NoteId,
    pub space: SpaceId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredLink {
    pub title: Title,
    pub target: Option<LinkTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedNote {
    pub note: NoteSummary,
    pub homonyms: Vec<NoteSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLink {
    pub title: Title,
    pub alias: Option<Text>,
    pub target: Option<LinkedNote>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub id: AttachmentId,
    pub space: SpaceId,
    pub note: NoteId,
    pub sha256: Sha256,
    pub media_type: ImageType,
    pub file_name: Text,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteTemplate {
    pub id: TemplateId,
    pub space: SpaceId,
    pub name: Title,
    pub body: Text,
}
