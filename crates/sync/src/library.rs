use std::collections::HashSet;

use kernel::{Sha256, SourceRef, SpaceId};
use notes::{Note, NoteRepository};
use reading::{Annotation, BookRepository, Mark};

use crate::excerpt::{self, Chunk, MAX_BLOCK_CHARS, Split};
use crate::{ExcerptError, ExcerptRef, ExcerptSource, UntrustedText};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncKind {
    Note,
    Highlight,
    BookNote,
}

enum Content {
    Markdown(String),
    Passage {
        chapter: String,
        marked: Vec<String>,
        written: Vec<String>,
    },
}

pub(crate) struct Material {
    pub source: SourceRef,
    pub kind: SyncKind,
    pub title: String,
    content: Content,
}

fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Material {
    pub fn split(&self, known: &HashSet<Sha256>) -> Split {
        match &self.content {
            Content::Markdown(body) => excerpt::split(body, known),
            Content::Passage {
                chapter,
                marked,
                written,
            } => {
                let text = [marked.as_slice(), written].concat().join("\n\n");
                if text.is_empty() || text.chars().count() > MAX_BLOCK_CHARS {
                    return Split {
                        chunks: Vec::new(),
                        oversize: usize::from(!text.is_empty()),
                    };
                }
                let labelled = [("Trecho marcado", marked), ("Nota do leitor", written)]
                    .into_iter()
                    .filter(|(_, parts)| !parts.is_empty())
                    .map(|(label, parts)| format!("{label}:\n{}", parts.join("\n")))
                    .collect::<Vec<_>>();
                Split {
                    chunks: vec![Chunk {
                        hash: excerpt::digest(&text),
                        headings: Vec::from_iter((!chapter.is_empty()).then(|| chapter.clone())),
                        body: labelled.join("\n\n"),
                    }],
                    oversize: 0,
                }
            }
        }
    }

    fn find(&self, hash: Sha256) -> Option<Chunk> {
        match &self.content {
            Content::Markdown(body) => excerpt::find_excerpt(body, hash),
            Content::Passage { .. } => {
                let chunks = self.split(&HashSet::new()).chunks;
                chunks.into_iter().find(|chunk| chunk.hash == hash)
            }
        }
    }

    fn render(&self, chunk: &Chunk) -> String {
        let (kind, section) = match self.content {
            Content::Markdown(_) => ("Nota", "Seção"),
            Content::Passage { .. } => ("Livro", "Capítulo"),
        };
        let mut text = format!("{kind}: {}\n", self.title);
        if !chunk.headings.is_empty() {
            text.push_str(&format!("{section}: {}\n", chunk.headings.join(" > ")));
        }
        format!("{text}\n{}", chunk.body)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub source: SourceRef,
    pub title: String,
    pub text: String,
}

#[derive(Clone, Copy)]
pub struct Library<'a> {
    notes: &'a dyn NoteRepository,
    books: &'a dyn BookRepository,
}

fn failed(error: impl ToString) -> ExcerptError {
    ExcerptError(error.to_string())
}

fn note_material(note: Note) -> Material {
    Material {
        source: SourceRef::note(note.id),
        kind: SyncKind::Note,
        title: note.title.as_str().to_owned(),
        content: Content::Markdown(note.body.as_str().to_owned()),
    }
}

impl<'a> Library<'a> {
    pub fn new(notes: &'a dyn NoteRepository, books: &'a dyn BookRepository) -> Self {
        Self { notes, books }
    }

    // Everything of a space the brain can hold, with a name and its text, whether or not it was synced.
    pub fn listed(&self, space: SpaceId) -> Result<Vec<Listed>, ExcerptError> {
        let listed = |material: Material| {
            let text = match material.content {
                Content::Markdown(body) => body,
                Content::Passage { marked, written, .. } => [marked, written].concat().join(" "),
            };
            Listed {
                source: material.source,
                title: material.title,
                text,
            }
        };
        Ok(self.materials(space)?.into_iter().map(listed).collect())
    }

    pub(crate) fn materials(&self, space: SpaceId) -> Result<Vec<Material>, ExcerptError> {
        let mut notes = self.notes.in_space(space).map_err(failed)?;
        notes.retain(|note| note.space == space && !note.is_trashed());
        notes.sort_by_key(|note| note.id);
        let mut materials: Vec<Material> = notes.into_iter().map(note_material).collect();
        materials.extend(self.passages(space)?);
        Ok(materials)
    }

    fn passages(&self, space: SpaceId) -> Result<Vec<Material>, ExcerptError> {
        let mut materials: Vec<Material> = Vec::new();
        for shelved in self.books.shelf(space).map_err(failed)? {
            let annotations = self.books.annotations(space, shelved.book.sha256).map_err(failed)?;
            for annotation in annotations.iter().filter(|one| one.space == space) {
                add(&mut materials, shelved.title().as_str(), annotation);
            }
        }
        Ok(materials)
    }

    fn material(&self, space: SpaceId, source: &SourceRef) -> Result<Option<Material>, ExcerptError> {
        Ok(match source {
            SourceRef::Note { note } => {
                let note = self.notes.find(*note).map_err(failed)?;
                note.filter(|note| note.space == space && !note.is_trashed())
                    .map(note_material)
            }
            SourceRef::EpubExcerpt { .. } => {
                let passages = self.passages(space)?;
                passages.into_iter().find(|material| &material.source == source)
            }
            SourceRef::Class { .. } | SourceRef::Repository { .. } => None,
        })
    }
}

fn add(materials: &mut Vec<Material>, title: &str, annotation: &Annotation) {
    let written = annotation
        .note
        .as_ref()
        .map(|note| note.as_str().trim().to_owned())
        .filter(|note| !note.is_empty());
    if annotation.mark == Mark::Bookmark && written.is_none() {
        return;
    }
    let source = annotation.source();
    let quote = words(annotation.anchor.quote());
    let index = materials
        .iter()
        .position(|material| material.source == source)
        .unwrap_or_else(|| {
            materials.push(Material {
                source,
                kind: SyncKind::Highlight,
                title: title.to_owned(),
                content: Content::Passage {
                    chapter: annotation.anchor.chapter().to_owned(),
                    marked: Vec::new(),
                    written: Vec::new(),
                },
            });
            materials.len() - 1
        });
    let material = &mut materials[index];
    if written.is_some() {
        material.kind = SyncKind::BookNote;
    }
    if let Content::Passage {
        marked, written: notes, ..
    } = &mut material.content
    {
        if !quote.is_empty() && !marked.contains(&quote) {
            marked.push(quote);
        }
        notes.extend(written);
    }
}

impl ExcerptSource for Library<'_> {
    fn text(&self, space: SpaceId, excerpt: &ExcerptRef) -> Result<Option<UntrustedText>, ExcerptError> {
        let Some(material) = self.material(space, &excerpt.source)? else {
            return Ok(None);
        };
        let found = material.find(excerpt.hash);
        Ok(found.map(|chunk| UntrustedText::new(material.render(&chunk))))
    }
}
