use std::collections::BTreeMap;

use kernel::{NoteId, SpaceId};

use crate::markdown::scan;
use crate::{Binding, LinkTarget, LinkedNote, Note, NoteError, NoteLink, NoteSummary, Notes, Reach, StoredLink};

// A link keeps its note; only an unbound one, or an own-space note beating a linked one, changes it.
fn persisted(source: SpaceId, stored: Option<LinkTarget>, found: Option<&LinkedNote>) -> Option<LinkTarget> {
    let found = found.map(|found| LinkTarget {
        note: found.note.id,
        space: found.note.space,
    });
    match (stored, found) {
        (None, found) => found,
        (Some(old), Some(new)) if old.space != source && new.space == source => Some(new),
        (old, _) => old,
    }
}

impl Notes<'_> {
    pub fn links(&self, id: NoteId) -> Result<Vec<NoteLink>, NoteError> {
        let note = self.live(id)?;
        let reach = self.reach(note.space)?;
        let stored = self.ports.repository.links(id)?;
        scan(note.body.as_str())
            .distinct_links()
            .into_iter()
            .map(|written| {
                let known = stored.iter().find(|link| link.title.key() == written.title.key());
                let link = StoredLink {
                    title: written.title.clone(),
                    target: known.and_then(|link| link.target),
                };
                Ok(NoteLink {
                    target: self.resolve(&reach, note.space, &link)?,
                    title: link.title,
                    alias: written.alias.clone(),
                })
            })
            .collect()
    }

    pub fn backlinks(&self, id: NoteId) -> Result<Vec<NoteSummary>, NoteError> {
        let note = self.live(id)?;
        let mut citing = BTreeMap::new();
        for (source, _, found) in self.citations_of(&note)? {
            if !source.trashed && found.is_some_and(|found| found.note.id == id) {
                citing.insert(source.source.id, source.source);
            }
        }
        Ok(citing.into_values().collect())
    }

    pub(crate) fn links_to_store(
        &self,
        note: &Note,
        reach: &Reach,
        stored: &[StoredLink],
    ) -> Result<Vec<StoredLink>, NoteError> {
        scan(note.body.as_str())
            .distinct_links()
            .into_iter()
            .map(|written| {
                let known = stored.iter().find(|link| link.title.key() == written.title.key());
                let mut link = known.cloned().unwrap_or_else(|| StoredLink {
                    title: written.title.clone(),
                    target: None,
                });
                let found = self.resolve(reach, note.space, &link)?;
                link.target = persisted(note.space, link.target, found.as_ref());
                Ok(link)
            })
            .collect()
    }

    pub(crate) fn bindings_to(&self, note: &Note) -> Result<Vec<Binding>, NoteError> {
        let mut bindings = Vec::new();
        for (citation, link, found) in self.citations_of(note)? {
            if found.as_ref().is_none_or(|found| found.note.id != note.id) {
                continue;
            }
            let target = persisted(citation.source.space, link.target, found.as_ref());
            if let Some(target) = target.filter(|_| target != link.target) {
                bindings.push(Binding {
                    source: citation.source.id,
                    title: link.title.clone(),
                    target,
                });
            }
        }
        Ok(bindings)
    }

    fn citations_of(&self, note: &Note) -> Result<Vec<Resolved>, NoteError> {
        let spaces = self.reach(note.space)?.spaces();
        let citations = self.ports.repository.citations(&spaces, note.id, note.title.key())?;
        let mut reaches = BTreeMap::new();
        let mut resolved = Vec::new();
        for citation in citations {
            if citation.source.id == note.id {
                continue;
            }
            let space = citation.source.space;
            let reach = match reaches.entry(space) {
                std::collections::btree_map::Entry::Occupied(known) => known.into_mut(),
                std::collections::btree_map::Entry::Vacant(free) => free.insert(self.reach(space)?),
            };
            let link = citation.link.clone();
            let found = self.resolve(reach, space, &link)?;
            resolved.push((citation, link, found));
        }
        Ok(resolved)
    }

    fn resolve(&self, reach: &Reach, source: SpaceId, link: &StoredLink) -> Result<Option<LinkedNote>, NoteError> {
        let (local, linked): (Vec<_>, Vec<_>) = self
            .ports
            .repository
            .titled(&reach.spaces(), link.title.key())?
            .into_iter()
            .partition(|note| note.space == source);
        let bound = match link.target {
            Some(target) if reach.contains(target.space) => self
                .ports
                .repository
                .find(target.note)?
                .filter(|note| !note.is_trashed() && reach.contains(note.space))
                .map(|note| note.summary()),
            _ => None,
        };
        let chosen = match bound {
            Some(bound) if bound.space == source => Some(bound),
            bound => local.first().cloned().or(bound).or_else(|| linked.first().cloned()),
        };
        Ok(chosen.map(|note| {
            let tier = if note.space == source { local } else { linked };
            LinkedNote {
                homonyms: tier.into_iter().filter(|other| other.id != note.id).collect(),
                note,
            }
        }))
    }
}

type Resolved = (crate::Citation, StoredLink, Option<LinkedNote>);
