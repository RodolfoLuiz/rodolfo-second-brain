use brain::{Authorship, Neighbor, NodeKind};
use kernel::{NodeId, NoteId, Sha256, SpaceId};
use notes::Note;
use spaces::{SearchScope, SpaceKind};

use crate::services::Services;
use crate::wording::class_time;

const QUOTE: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Note(NoteId),
    Tag {
        space: SpaceId,
        key: String,
        text: String,
    },
    Book {
        space: SpaceId,
        book: Sha256,
    },
    Concept {
        space: SpaceId,
        node: NodeId,
        label: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Item(Item),
    Classes(SpaceId),
    Excerpt { space: SpaceId, book: Sha256, cfi: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    pub kind: &'static str,
    pub label: String,
    pub space: SpaceId,
    pub authorship: Authorship,
    // Where the relation was written.
    pub origin: &'static str,
    pub target: Option<Target>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relations {
    pub title: String,
    pub space: SpaceId,
    pub related: Vec<Related>,
}

fn failed(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn own(kind: &'static str, label: String, space: SpaceId, origin: &'static str, target: Option<Target>) -> Related {
    Related {
        kind,
        label,
        space,
        authorship: Authorship::User,
        origin,
        target,
    }
}

fn scope(services: &Services, space: SpaceId) -> Result<SearchScope, String> {
    services.spaces().search_scope(space).map_err(failed)
}

// Only the space of the item and the ones linked to it are ever read.
pub fn relations(services: &Services, item: &Item) -> Result<Relations, String> {
    match item {
        Item::Note(id) => of_note(services, *id),
        Item::Tag { space, key, text } => of_tag(services, *space, key, text),
        Item::Book { space, book } => of_book(services, *space, *book),
        Item::Concept { space, node, label } => of_concept(services, *space, *node, label),
    }
}

fn of_note(services: &Services, id: NoteId) -> Result<Relations, String> {
    let notes = services.notes();
    let note = notes.open(id).map_err(failed)?;
    let scope = scope(services, note.space)?;
    let mut related = Vec::new();
    for tag in &note.tags {
        let target = Item::Tag {
            space: note.space,
            key: tag.key().to_owned(),
            text: tag.as_str().to_owned(),
        };
        let label = format!("#{}", tag.as_str());
        let origin = "tag escrita nesta nota";
        related.push(own("Tag", label, note.space, origin, Some(Target::Item(target))));
    }
    for link in notes.links(id).map_err(failed)? {
        let Some(found) = link.target.filter(|found| scope.contains(found.note.space)) else {
            continue;
        };
        let target = Some(Target::Item(Item::Note(found.note.id)));
        let label = found.note.title.as_str().to_owned();
        let origin = "ligação escrita nesta nota";
        related.push(own("Nota", label, found.note.space, origin, target));
    }
    for citing in notes.backlinks(id).map_err(failed)? {
        if !scope.contains(citing.space) {
            continue;
        }
        let target = Some(Target::Item(Item::Note(citing.id)));
        let label = citing.title.as_str().to_owned();
        let origin = "ligação escrita naquela nota";
        related.push(own("Nota", label, citing.space, origin, target));
    }
    related.extend(classes(services, &scope, id)?);
    related.extend(repositories(services, &note)?);
    related.extend(concepts_of(services, &scope, &note)?);
    Ok(Relations {
        title: note.title.as_str().to_owned(),
        space: note.space,
        related,
    })
}

fn classes(services: &Services, scope: &SearchScope, note: NoteId) -> Result<Vec<Related>, String> {
    let events = services.classes.repository.events().map_err(failed)?;
    Ok(events
        .into_iter()
        .filter_map(|event| {
            let written = event.note?;
            (written.note == note && scope.contains(written.study)).then(|| {
                let label = format!("{} · {}", event.title, class_time(services.clock.as_ref(), &event));
                let origin = "aula anotada nesta nota";
                own(
                    "Aula",
                    label,
                    written.study,
                    origin,
                    Some(Target::Classes(written.study)),
                )
            })
        })
        .collect())
}

fn repositories(services: &Services, note: &Note) -> Result<Vec<Related>, String> {
    let space = services.spaces.find(note.space).map_err(failed)?;
    if space.is_none_or(|space| space.kind != SpaceKind::Project) {
        return Ok(Vec::new());
    }
    let linked = services.projects().repositories(note.space).map_err(failed)?;
    Ok(linked
        .into_iter()
        .map(|repository| {
            let link = repository.link;
            let folder = link.folder.map(|folder| folder.display().to_string());
            let label = folder.or(link.remote).unwrap_or_default();
            let origin = "repositório ligado ao projeto desta nota";
            own("Repositório", label, note.space, origin, None)
        })
        .collect())
}

fn concept(neighbor: Neighbor) -> Option<Related> {
    let node = neighbor.node;
    (node.kind == NodeKind::Concept).then(|| Related {
        kind: "Conceito",
        label: node.label.clone(),
        space: node.space,
        authorship: neighbor.authorship,
        origin: "conceito desta nota",
        target: Some(Target::Item(Item::Concept {
            space: node.space,
            node: node.id,
            label: node.label,
        })),
    })
}

fn concepts_of(services: &Services, scope: &SearchScope, note: &Note) -> Result<Vec<Related>, String> {
    let nodes = services
        .graph
        .find_nodes(scope, NodeKind::Note, &note.id.to_string())
        .map_err(failed)?;
    let mut related = Vec::new();
    for node in nodes.into_iter().filter(|node| node.space == note.space) {
        let neighbors = services.graph.relations(scope, node.id).map_err(failed)?;
        related.extend(neighbors.into_iter().filter_map(concept));
    }
    Ok(related)
}

fn of_concept(services: &Services, space: SpaceId, node: NodeId, label: &str) -> Result<Relations, String> {
    let scope = scope(services, space)?;
    let mut related = Vec::new();
    for neighbor in services.graph.relations(&scope, node).map_err(failed)? {
        let Ok(id) = neighbor.node.key.parse::<NoteId>() else {
            continue;
        };
        // A note that left since the relation was recorded is not shown.
        let Ok(note) = services.notes().open(id) else {
            continue;
        };
        related.push(Related {
            kind: "Nota",
            label: note.title.as_str().to_owned(),
            space: note.space,
            authorship: neighbor.authorship,
            origin: "nota que trata do conceito",
            target: Some(Target::Item(Item::Note(id))),
        });
    }
    Ok(Relations {
        title: label.to_owned(),
        space,
        related,
    })
}

fn of_tag(services: &Services, space: SpaceId, key: &str, text: &str) -> Result<Relations, String> {
    let mut related = Vec::new();
    for space in scope(services, space)?.spaces() {
        let notes = services.notes.in_space(space).map_err(failed)?;
        let tagged = notes
            .into_iter()
            .filter(|note| !note.is_trashed() && note.tags.iter().any(|tag| tag.key() == key));
        for note in tagged {
            let target = Some(Target::Item(Item::Note(note.id)));
            let label = note.title.as_str().to_owned();
            related.push(own("Nota", label, space, "tem esta tag", target));
        }
    }
    Ok(Relations {
        title: format!("#{text}"),
        space,
        related,
    })
}

fn of_book(services: &Services, space: SpaceId, book: Sha256) -> Result<Relations, String> {
    let reading = services.library.reading();
    let mut title = None;
    let mut related = Vec::new();
    for reached in scope(services, space)?.spaces() {
        // Projects have no shelf.
        let Ok(shelf) = reading.shelf(reached) else {
            continue;
        };
        let Some(found) = shelf.into_iter().find(|one| one.book.sha256 == book) else {
            continue;
        };
        if reached == space {
            title = Some(found.title().as_str().to_owned());
        }
        for annotation in reading.annotations(reached, book).map_err(failed)? {
            let (kind, origin) = match annotation.note {
                Some(_) => ("Nota de livro", "escrita por você neste livro"),
                None => ("Marcação", "feita por você neste livro"),
            };
            let written = annotation.note.as_ref().map(|note| note.as_str());
            let label = written.unwrap_or_else(|| annotation.anchor.quote());
            let label = label.chars().take(QUOTE).collect();
            let target = Some(Target::Excerpt {
                space: reached,
                book,
                cfi: annotation.anchor.cfi().as_str().to_owned(),
            });
            related.push(own(kind, label, reached, origin, target));
        }
    }
    let title = title.ok_or_else(|| "o livro não está mais neste estudo".to_owned())?;
    Ok(Relations { title, space, related })
}
