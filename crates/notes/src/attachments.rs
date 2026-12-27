use kernel::{AttachmentId, NoteId, Sha256, SpaceId};

use crate::markdown::scan;
use crate::{Attachment, ImageType, MAX_IMAGE_BYTES, Note, NoteError, Notes, Text};

impl Notes<'_> {
    pub fn attach_image(&self, id: NoteId, file_name: &str, bytes: &[u8]) -> Result<Attachment, NoteError> {
        let note = self.live(id)?;
        self.active_reach(note.space)?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(NoteError::ImageTooLarge);
        }
        let media_type = ImageType::detect(bytes).ok_or(NoteError::UnsupportedImage)?;
        // The file goes to disk before the row: an orphan blob is harmless, a row without blob is not.
        let attachment = Attachment {
            id: AttachmentId::from(self.ports.ids.next_id()),
            space: note.space,
            note: note.id,
            sha256: self.ports.blobs.put(bytes)?,
            media_type,
            file_name: Text::new(file_name),
            created_at: self.now()?,
        };
        Ok(self.ports.repository.add_attachment(&attachment)?)
    }

    pub fn image(&self, id: NoteId, hash: Sha256) -> Result<(ImageType, Vec<u8>), NoteError> {
        self.live(id)?;
        let attachments = self.ports.repository.attachments(id)?;
        let found = attachments.iter().find(|attachment| attachment.sha256 == hash);
        let media_type = found.ok_or(NoteError::ImageNotFound)?.media_type;
        Ok((media_type, self.ports.blobs.get(hash)?))
    }

    pub fn image_in_space(&self, space: SpaceId, hash: Sha256) -> Result<(ImageType, Vec<u8>), NoteError> {
        let found = self.ports.repository.attachment_in_space(space, hash)?;
        let media_type = found.ok_or(NoteError::ImageNotFound)?.media_type;
        Ok((media_type, self.ports.blobs.get(hash)?))
    }

    pub(crate) fn adopted_attachments(&self, note: &Note) -> Result<Vec<Attachment>, NoteError> {
        let owned = self.ports.repository.attachments(note.id)?;
        let mut adopted: Vec<Attachment> = Vec::new();
        for (_, hash) in scan(note.body.as_str()).images {
            let known = owned.iter().chain(&adopted).any(|one| one.sha256 == hash);
            if known {
                continue;
            }
            if let Some(source) = self.ports.repository.attachment_in_space(note.space, hash)? {
                adopted.push(Attachment {
                    id: AttachmentId::from(self.ports.ids.next_id()),
                    note: note.id,
                    created_at: note.updated_at,
                    ..source
                });
            }
        }
        Ok(adopted)
    }
}
