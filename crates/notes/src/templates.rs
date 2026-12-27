use kernel::{SpaceId, TemplateId};

use crate::template::fill;
use crate::{BuiltinTemplate, Note, NoteDraft, NoteError, NoteTemplate, Notes, TemplateRef, Text, Title};

impl Notes<'_> {
    pub fn create_from_template(&self, space: SpaceId, title: &str, template: TemplateRef) -> Result<Note, NoteError> {
        let body = match template {
            TemplateRef::Builtin(builtin) => builtin.body().to_owned(),
            TemplateRef::Custom(id) => {
                let found = self.templates(space)?.into_iter().find(|one| one.id == id);
                found.ok_or(NoteError::TemplateNotFound)?.body.as_str().to_owned()
            }
        };
        let now = self.now()?;
        let local = now.to_offset(self.ports.clock.local_offset(now));
        let body = fill(&body, &Title::new(title)?, local);
        self.create(
            space,
            NoteDraft {
                title,
                body: &body,
                tags: &[],
            },
        )
    }

    pub fn templates(&self, space: SpaceId) -> Result<Vec<NoteTemplate>, NoteError> {
        let mut templates = self.ports.repository.templates(space)?;
        templates.sort_by(|one, other| one.name.key().cmp(other.name.key()));
        Ok(templates)
    }

    pub fn create_template(&self, space: SpaceId, name: &str, body: &str) -> Result<NoteTemplate, NoteError> {
        self.active_reach(space)?;
        let template = NoteTemplate {
            id: TemplateId::from(self.ports.ids.next_id()),
            space,
            name: Title::new(name)?,
            body: Text::new(body),
        };
        let builtin = |one: BuiltinTemplate| Title::new(one.name()).is_ok_and(|name| name.key() == template.name.key());
        if BuiltinTemplate::ALL.into_iter().any(builtin) {
            return Err(NoteError::TemplateNameTaken);
        }
        self.ports.repository.insert_template(&template)?;
        Ok(template)
    }

    pub fn delete_template(&self, space: SpaceId, id: TemplateId) -> Result<(), NoteError> {
        self.active_reach(space)?;
        Ok(self.ports.repository.delete_template(space, id)?)
    }
}
