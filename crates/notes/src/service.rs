use kernel::{BlobError, BlobStore, Clock, IdGenerator, NoteId, SpaceId};
use time::OffsetDateTime;

use crate::text::fold;
use crate::{
    Author, ExportError, Note, NoteChange, NoteRepository, NoteRepositoryError, NoteSummary, Reach, ReachError,
    SpaceReach, Tag, Text, Title,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoteError {
    #[error("o título da nota não pode ficar vazio")]
    EmptyTitle,
    #[error("o título não pode ter mais de 200 caracteres, quebras de linha, colchetes nem barra vertical")]
    InvalidTitle,
    #[error("a tag não pode ficar vazia, passar de 64 caracteres nem ter vírgula ou quebra de linha")]
    InvalidTag,
    #[error("nota não encontrada")]
    NotFound,
    #[error("espaço não encontrado")]
    SpaceNotFound,
    #[error("o espaço está arquivado; reative-o para continuar")]
    SpaceArchived,
    #[error("a nota foi alterada por outra gravação; recarregue antes de salvar")]
    Conflict,
    #[error("ferramentas não podem alterar notas escritas ou editadas pelo usuário")]
    NotEditableByTool,
    #[error("o prazo de 30 dias para recuperar a nota terminou")]
    Expired,
    #[error("o arquivo não é uma imagem PNG, JPEG, GIF ou WebP")]
    UnsupportedImage,
    #[error("a imagem passa de 20 MiB")]
    ImageTooLarge,
    #[error("imagem não encontrada")]
    ImageNotFound,
    #[error("modelo não encontrado")]
    TemplateNotFound,
    #[error("já existe um modelo com esse nome neste espaço")]
    TemplateNameTaken,
    #[error("{0}")]
    Repository(NoteRepositoryError),
    #[error("{0}")]
    Reach(ReachError),
    #[error("{0}")]
    Blob(#[from] BlobError),
    #[error("{0}")]
    Export(#[from] ExportError),
}

impl From<NoteRepositoryError> for NoteError {
    fn from(error: NoteRepositoryError) -> Self {
        match error {
            NoteRepositoryError::NotFound => Self::NotFound,
            NoteRepositoryError::Conflict => Self::Conflict,
            NoteRepositoryError::NameTaken => Self::TemplateNameTaken,
            other => Self::Repository(other),
        }
    }
}

impl From<ReachError> for NoteError {
    fn from(error: ReachError) -> Self {
        match error {
            ReachError::NotFound => Self::SpaceNotFound,
            other => Self::Reach(other),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct NoteDraft<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub tags: &'a [&'a str],
}

#[derive(Clone, Copy, Default)]
pub struct NoteEdit<'a> {
    pub title: Option<&'a str>,
    pub body: Option<&'a str>,
    pub tags: Option<&'a [&'a str]>,
}

#[derive(Clone, Copy)]
pub struct Ports<'a> {
    pub repository: &'a dyn NoteRepository,
    pub reach: &'a dyn SpaceReach,
    pub blobs: &'a dyn BlobStore,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Notes<'a> {
    pub(crate) ports: Ports<'a>,
}

impl<'a> Notes<'a> {
    pub fn new(ports: Ports<'a>) -> Self {
        Self { ports }
    }

    pub fn create(&self, space: SpaceId, draft: NoteDraft<'_>) -> Result<Note, NoteError> {
        self.insert(NoteId::from(self.ports.ids.next_id()), space, draft, Author::User)
    }

    // For a caller that has to record the identifier before the note exists.
    pub fn create_with_id(&self, id: NoteId, space: SpaceId, draft: NoteDraft<'_>) -> Result<Note, NoteError> {
        self.insert(id, space, draft, Author::User)
    }

    pub fn create_by_tool(&self, space: SpaceId, draft: NoteDraft<'_>) -> Result<Note, NoteError> {
        self.insert(NoteId::from(self.ports.ids.next_id()), space, draft, Author::Tool)
    }

    pub fn open(&self, id: NoteId) -> Result<Note, NoteError> {
        self.live(id)
    }

    pub fn list(&self, space: SpaceId) -> Result<Vec<NoteSummary>, NoteError> {
        let notes = self.ports.repository.in_space(space)?;
        Ok(notes
            .iter()
            .filter(|note| !note.is_trashed())
            .map(Note::summary)
            .collect())
    }

    // A user edit takes a tool note away from tools for good.
    pub fn save(&self, id: NoteId, expected: u64, edit: NoteEdit<'_>) -> Result<Note, NoteError> {
        let note = self.live(id)?;
        let edited_by_user = note.author == Author::Tool;
        self.apply(note, expected, edit, edited_by_user)
    }

    pub fn update_by_tool(
        &self,
        space: SpaceId,
        id: NoteId,
        expected: u64,
        edit: NoteEdit<'_>,
    ) -> Result<Note, NoteError> {
        let note = self.live(id)?;
        if note.space != space {
            return Err(NoteError::NotFound);
        }
        if note.author != Author::Tool || note.edited_by_user {
            return Err(NoteError::NotEditableByTool);
        }
        self.apply(note, expected, edit, false)
    }

    pub fn quick_open(&self, space: SpaceId, query: &str) -> Result<Vec<NoteSummary>, NoteError> {
        if !self.reach(space)?.is_active() {
            return Ok(Vec::new());
        }
        let query = fold(query);
        let mut notes = self.list(space)?;
        notes.retain(|note| note.title.key().contains(&query));
        Ok(notes)
    }

    pub(crate) fn live(&self, id: NoteId) -> Result<Note, NoteError> {
        let note = self.ports.repository.find(id)?;
        note.filter(|note| !note.is_trashed()).ok_or(NoteError::NotFound)
    }

    pub(crate) fn reach(&self, space: SpaceId) -> Result<Reach, NoteError> {
        Ok(self.ports.reach.reach(space)?)
    }

    pub(crate) fn active_reach(&self, space: SpaceId) -> Result<Reach, NoteError> {
        let reach = self.reach(space)?;
        reach.is_active().then_some(reach).ok_or(NoteError::SpaceArchived)
    }

    // Repositories keep whole milliseconds.
    pub(crate) fn now(&self) -> Result<OffsetDateTime, NoteError> {
        let now = self.ports.clock.now_utc();
        Ok(now
            .replace_nanosecond(now.nanosecond() / 1_000_000 * 1_000_000)
            .unwrap_or(now))
    }

    fn insert(&self, id: NoteId, space: SpaceId, draft: NoteDraft<'_>, author: Author) -> Result<Note, NoteError> {
        let reach = self.active_reach(space)?;
        let now = self.now()?;
        let note = Note {
            id,
            space,
            title: Title::new(draft.title)?,
            body: Text::new(draft.body),
            tags: tags(draft.tags)?,
            author,
            edited_by_user: false,
            created_at: now,
            updated_at: now,
            deleted_at: None,
            revision: 1,
        };
        let change = NoteChange {
            note: &note,
            links: &self.links_to_store(&note, &reach, &[])?,
            bindings: &[],
            attachments: &self.adopted_attachments(&note)?,
        };
        self.ports.repository.insert(change)?;
        Ok(note)
    }

    fn apply(&self, old: Note, expected: u64, edit: NoteEdit<'_>, by_user: bool) -> Result<Note, NoteError> {
        let reach = self.active_reach(old.space)?;
        if old.revision != expected {
            return Err(NoteError::Conflict);
        }
        let mut note = old.clone();
        if let Some(title) = edit.title {
            note.title = Title::new(title)?;
        }
        if let Some(body) = edit.body {
            note.body = Text::new(body);
        }
        if let Some(names) = edit.tags {
            note.tags = tags(names)?;
        }
        if note == old {
            return Ok(old);
        }
        note.edited_by_user |= by_user;
        note.updated_at = self.now()?;
        note.revision += 1;
        let bindings = if note.title.key() == old.title.key() {
            Vec::new()
        } else {
            self.bindings_to(&old)?
        };
        let stored = self.ports.repository.links(note.id)?;
        let change = NoteChange {
            note: &note,
            links: &self.links_to_store(&note, &reach, &stored)?,
            bindings: &bindings,
            attachments: &self.adopted_attachments(&note)?,
        };
        self.ports.repository.update(change, expected)?;
        Ok(note)
    }
}

fn tags(names: &[&str]) -> Result<Vec<Tag>, NoteError> {
    let mut found: Vec<Tag> = names.iter().map(|name| Tag::new(name)).collect::<Result<_, _>>()?;
    found.sort_by(|one, other| one.key().cmp(other.key()));
    found.dedup_by(|later, first| later.key() == first.key());
    Ok(found)
}
