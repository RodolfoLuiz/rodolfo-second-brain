use std::sync::Barrier;
use std::thread;

use kernel::{AttachmentId, IdGenerator, NoteId, Sha256, SpaceId, TemplateId};
use notes::{
    Attachment, Author, Binding, ImageType, LinkTarget, Note, NoteChange, NoteRepository, NoteRepositoryError,
    NoteTemplate, StoredLink, Tag, Text, Title,
};
use spaces::{Space, SpaceKind, SpaceLink, SpaceName, SpaceRepository};
use time::OffsetDateTime;
use time::macros::datetime;

use crate::SequentialIds;

type Outcome = Result<(), NoteRepositoryError>;

const NOW: OffsetDateTime = datetime!(2026-03-10 12:00:00.123 UTC);

#[macro_export]
macro_rules! note_repository_contract {
    ($store:expr) => {
        $crate::note_repository_contract!(
            @cases $store;
            nota_grava_e_le_de_volta,
            identificador_de_nota_repetido_e_recusado,
            revisao_esperada_protege_a_gravacao,
            ligacoes_sao_gravadas_por_diferenca,
            gravacao_sem_destino_nao_apaga_o_vinculo,
            ligacao_inalterada_para_espaco_desligado_sobrevive_a_gravacao,
            titulos_e_citacoes_ficam_nos_espacos_pedidos,
            expurgo_remove_a_nota_e_solta_quem_apontava,
            anexo_e_unico_por_nota_e_conteudo,
            modelos_sao_por_espaco_com_nome_unico,
            so_uma_gravacao_simultanea_vence
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), ::notes::NoteRepositoryError> {
            let (open, _guard) = $store;
            $crate::contract::notes::$case(&open)
        }
    )+};
}

struct World<N> {
    spaces: Box<dyn SpaceRepository>,
    notes: N,
    ids: SequentialIds,
}

fn world<S: SpaceRepository + 'static, N: NoteRepository>(open: &dyn Fn() -> (S, N)) -> World<N> {
    let (spaces, notes) = open();
    World {
        spaces: Box::new(spaces),
        notes,
        ids: SequentialIds::default(),
    }
}

impl<N: NoteRepository> World<N> {
    fn space(&self, name: &str) -> SpaceId {
        let Ok(name) = SpaceName::new(name) else {
            panic!("invalid space name in contract");
        };
        let space = Space {
            id: SpaceId::from(self.ids.next_id()),
            kind: SpaceKind::Study,
            name,
            archived: false,
        };
        if let Err(error) = self.spaces.insert(&space) {
            panic!("contract space: {error}");
        }
        space.id
    }

    fn link(&self, one: SpaceId, other: SpaceId, linked: bool) {
        let Ok(link) = SpaceLink::new(one, other) else {
            panic!("invalid link in contract");
        };
        let outcome = if linked {
            self.spaces.add_link(link)
        } else {
            self.spaces.remove_link(link)
        };
        if let Err(error) = outcome {
            panic!("contract link: {error}");
        }
    }

    fn draft(&self, space: SpaceId, heading: &str) -> Note {
        Note {
            id: NoteId::from(self.ids.next_id()),
            space,
            title: title(heading),
            body: Text::new("corpo 'com' acento é\r\n$x$"),
            tags: Vec::new(),
            author: Author::User,
            edited_by_user: false,
            created_at: NOW,
            updated_at: NOW,
            deleted_at: None,
            revision: 1,
        }
    }

    fn note(&self, space: SpaceId, heading: &str, links: &[StoredLink]) -> Result<Note, NoteRepositoryError> {
        let note = self.draft(space, heading);
        self.notes.insert(change(&note, links))?;
        Ok(note)
    }

    fn attachment(&self, note: &Note, hash: u8) -> Attachment {
        Attachment {
            id: AttachmentId::from(self.ids.next_id()),
            space: note.space,
            note: note.id,
            sha256: Sha256::from_bytes([hash; 32]),
            media_type: ImageType::Png,
            file_name: Text::new("figura.png"),
            created_at: NOW,
        }
    }
}

fn title(text: &str) -> Title {
    let Ok(title) = Title::new(text) else {
        panic!("invalid title in contract");
    };
    title
}

fn tag(text: &str) -> Tag {
    let Ok(tag) = Tag::new(text) else {
        panic!("invalid tag in contract");
    };
    tag
}

fn change<'a>(note: &'a Note, links: &'a [StoredLink]) -> NoteChange<'a> {
    NoteChange {
        note,
        links,
        bindings: &[],
        attachments: &[],
    }
}

fn pending(text: &str) -> StoredLink {
    StoredLink {
        title: title(text),
        target: None,
    }
}

fn to(text: &str, note: &Note) -> StoredLink {
    StoredLink {
        title: title(text),
        target: Some(LinkTarget {
            note: note.id,
            space: note.space,
        }),
    }
}

fn next(note: &Note) -> Note {
    Note {
        revision: note.revision + 1,
        ..note.clone()
    }
}

pub fn nota_grava_e_le_de_volta<S: SpaceRepository + 'static, N: NoteRepository>(open: &dyn Fn() -> (S, N)) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let target = world.note(space, "Alvo", &[])?;
    let note = Note {
        tags: vec![tag("álgebra"), tag("Prova")],
        author: Author::Tool,
        edited_by_user: true,
        deleted_at: Some(NOW + time::Duration::milliseconds(1)),
        revision: 7,
        ..world.draft(space, "Nota É")
    };
    let links = [to("Alvo", &target), pending("Falta")];
    let attachment = world.attachment(&note, 1);
    world.notes.insert(NoteChange {
        attachments: std::slice::from_ref(&attachment),
        ..change(&note, &links)
    })?;

    let reopened = open().1;
    let sorted = Note {
        tags: vec![tag("Prova"), tag("álgebra")],
        ..note.clone()
    };
    assert_eq!(reopened.find(note.id)?, Some(sorted.clone()));
    assert_eq!(reopened.in_space(space)?, vec![target, sorted]);
    assert_eq!(reopened.links(note.id)?, links.to_vec());
    assert_eq!(reopened.attachments(note.id)?, vec![attachment]);
    assert_eq!(reopened.find(NoteId::from(world.ids.next_id()))?, None);
    Ok(())
}

pub fn identificador_de_nota_repetido_e_recusado<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let first = world.note(space, "a", &[])?;
    let clash = Note {
        title: title("b"),
        ..first.clone()
    };

    let refused = world.notes.insert(change(&clash, &[pending("x")]));

    assert_eq!(refused, Err(NoteRepositoryError::DuplicateId));
    assert_eq!(world.notes.find(first.id)?, Some(first.clone()));
    assert_eq!(world.notes.links(first.id)?, Vec::new());
    Ok(())
}

pub fn revisao_esperada_protege_a_gravacao<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let note = world.note(space, "a", &[pending("antes")])?;
    let update = Note {
        body: Text::new("novo"),
        tags: vec![tag("t")],
        ..next(&note)
    };

    let stale = world.notes.update(change(&update, &[pending("depois")]), 2);

    assert_eq!(stale, Err(NoteRepositoryError::Conflict));
    assert_eq!(world.notes.find(note.id)?, Some(note.clone()));
    assert_eq!(world.notes.links(note.id)?, vec![pending("antes")]);
    world.notes.update(change(&update, &[pending("depois")]), 1)?;
    assert_eq!(world.notes.find(note.id)?, Some(update));
    let absent = world.draft(space, "b");
    let missing = world.notes.update(change(&absent, &[]), 1);
    assert_eq!(missing, Err(NoteRepositoryError::NotFound));
    Ok(())
}

pub fn ligacoes_sao_gravadas_por_diferenca<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let target = world.note(space, "Alvo", &[])?;
    let source = world.note(space, "a", &[pending("Alvo"), pending("sai")])?;
    let other = world.note(space, "b", &[pending("Alvo")])?;
    let bindings = [
        Binding {
            source: other.id,
            title: title("Alvo"),
            target: LinkTarget { note: target.id, space },
        },
        Binding {
            source: other.id,
            title: title("inexistente"),
            target: LinkTarget { note: target.id, space },
        },
    ];
    let update = next(&source);

    world.notes.update(
        NoteChange {
            bindings: &bindings,
            ..change(&update, &[to("ALVO", &target), pending("entra")])
        },
        1,
    )?;

    assert_eq!(
        world.notes.links(source.id)?,
        vec![to("Alvo", &target), pending("entra")]
    );
    assert_eq!(world.notes.links(other.id)?, vec![to("Alvo", &target)]);
    assert_eq!(world.notes.find(other.id)?, Some(other));
    Ok(())
}

pub fn gravacao_sem_destino_nao_apaga_o_vinculo<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let target = world.note(space, "Alvo", &[])?;
    let source = world.note(space, "a", &[to("Alvo", &target)])?;

    world.notes.update(change(&next(&source), &[pending("Alvo")]), 1)?;

    assert_eq!(world.notes.links(source.id)?, vec![to("Alvo", &target)]);
    Ok(())
}

pub fn ligacao_inalterada_para_espaco_desligado_sobrevive_a_gravacao<
    S: SpaceRepository + 'static,
    N: NoteRepository,
>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let [ml, stats] = ["ML", "Estatística"].map(|name| world.space(name));
    world.link(ml, stats, true);
    let target = world.note(stats, "Alvo", &[])?;
    let source = world.note(ml, "a", &[to("Alvo", &target)])?;
    world.link(ml, stats, false);

    world.notes.update(change(&next(&source), &[to("Alvo", &target)]), 1)?;

    assert_eq!(world.notes.links(source.id)?, vec![to("Alvo", &target)]);
    Ok(())
}

pub fn titulos_e_citacoes_ficam_nos_espacos_pedidos<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let [ml, stats, french] = ["ML", "Estatística", "Francês"].map(|name| world.space(name));
    world.link(ml, stats, true);
    let near = world.note(ml, "Média", &[])?;
    let far = world.note(stats, "MÉDIA", &[])?;
    let foreign = world.note(french, "média", &[pending("Média")])?;
    let by_title = world.note(ml, "a", &[pending("média")])?;
    let by_id = world.note(stats, "b", &[to("outro nome", &near), pending("nada")])?;
    let gone = Note {
        deleted_at: Some(NOW),
        ..world.draft(ml, "média")
    };
    world.notes.insert(change(&gone, &[pending("média")]))?;

    let found: Vec<NoteId> = world
        .notes
        .titled(&[stats, ml], "média")?
        .iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(found, vec![near.id, far.id]);
    assert_eq!(world.notes.titled(&[], "média")?, Vec::new());

    let mut citations = world.notes.citations(&[ml, stats], near.id, "média")?;
    citations.sort_by_key(|citation| citation.source.id);
    let found: Vec<(NoteId, bool, StoredLink)> = citations
        .into_iter()
        .map(|citation| (citation.source.id, citation.trashed, citation.link))
        .collect();
    assert_eq!(
        found,
        vec![
            (by_title.id, false, pending("média")),
            (by_id.id, false, to("outro nome", &near)),
            (gone.id, true, pending("média")),
        ]
    );
    assert_eq!(world.notes.citations(&[french], near.id, "média")?.len(), 1);
    assert_eq!(world.notes.find(foreign.id)?.map(|note| note.space), Some(french));
    Ok(())
}

pub fn expurgo_remove_a_nota_e_solta_quem_apontava<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let [ml, stats] = ["ML", "Estatística"].map(|name| world.space(name));
    world.link(ml, stats, true);
    let target = Note {
        deleted_at: Some(NOW),
        ..world.draft(stats, "Alvo")
    };
    let attachment = world.attachment(&target, 1);
    world.notes.insert(NoteChange {
        attachments: std::slice::from_ref(&attachment),
        ..change(&target, &[pending("x")])
    })?;
    let alive = world.note(ml, "a", &[to("Alvo", &target)])?;
    world.link(ml, stats, false);

    let earlier = NOW - time::Duration::milliseconds(1);
    assert_eq!(world.notes.trashed_until(earlier)?, Vec::new());
    assert!(!world.notes.purge(target.id, earlier)?);
    assert!(!world.notes.purge(alive.id, NOW)?);
    assert_eq!(world.notes.trashed_until(NOW)?, vec![target.summary()]);
    assert!(world.notes.purge(target.id, NOW)?);

    assert_eq!(world.notes.find(target.id)?, None);
    assert_eq!(world.notes.links(target.id)?, Vec::new());
    assert_eq!(world.notes.attachments(target.id)?, Vec::new());
    assert_eq!(world.notes.links(alive.id)?, vec![pending("Alvo")]);
    Ok(())
}

pub fn anexo_e_unico_por_nota_e_conteudo<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let [ml, french] = ["ML", "Francês"].map(|name| world.space(name));
    let note = world.note(ml, "a", &[])?;
    let other = world.note(ml, "b", &[])?;
    let first = world.attachment(&note, 1);

    assert_eq!(world.notes.add_attachment(&first)?, first);
    assert_eq!(world.notes.add_attachment(&world.attachment(&note, 1))?, first);
    let second = world.notes.add_attachment(&world.attachment(&other, 1))?;

    assert_eq!(world.notes.attachments(note.id)?, vec![first.clone()]);
    assert_eq!(world.notes.attachments(other.id)?, vec![second]);
    assert_eq!(world.notes.attachment_in_space(ml, first.sha256)?, Some(first.clone()));
    assert_eq!(world.notes.attachment_in_space(french, first.sha256)?, None);
    let misplaced = Attachment {
        space: french,
        ..world.attachment(&note, 2)
    };
    assert_eq!(
        world.notes.add_attachment(&misplaced),
        Err(NoteRepositoryError::NotFound)
    );
    Ok(())
}

pub fn modelos_sao_por_espaco_com_nome_unico<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    let world = world(open);
    let [ml, french] = ["ML", "Francês"].map(|name| world.space(name));
    let template = |space, name: &str| NoteTemplate {
        id: TemplateId::from(world.ids.next_id()),
        space,
        name: title(name),
        body: Text::new("## Seção\n"),
    };
    let first = template(ml, "Resumo");
    let elsewhere = template(french, "Resumo");
    world.notes.insert_template(&first)?;
    world.notes.insert_template(&elsewhere)?;

    let clash = world.notes.insert_template(&template(ml, "RESUMO"));

    assert_eq!(clash, Err(NoteRepositoryError::NameTaken));
    assert_eq!(world.notes.templates(ml)?, vec![first.clone()]);
    let foreign = world.notes.delete_template(french, first.id);
    assert_eq!(foreign, Err(NoteRepositoryError::NotFound));
    world.notes.delete_template(ml, first.id)?;
    assert_eq!(world.notes.templates(ml)?, Vec::new());
    assert_eq!(world.notes.templates(french)?, vec![elsewhere]);
    Ok(())
}

pub fn so_uma_gravacao_simultanea_vence<S: SpaceRepository + 'static, N: NoteRepository>(
    open: &dyn Fn() -> (S, N),
) -> Outcome {
    const WRITERS: usize = 8;
    let world = world(open);
    let space = world.space("ML");
    let mut note = world.note(space, "a", &[])?;

    for _ in 0..5 {
        let start = Barrier::new(WRITERS);
        let outcomes: Vec<Outcome> = thread::scope(|scope| {
            let writers: Vec<_> = (0..WRITERS)
                .map(|writer| {
                    let repository = open().1;
                    let candidate = Note {
                        body: Text::new(format!("autor {writer}")),
                        ..next(&note)
                    };
                    let (start, expected) = (&start, note.revision);
                    scope.spawn(move || {
                        start.wait();
                        repository.update(change(&candidate, &[pending("x")]), expected)
                    })
                })
                .collect();
            writers
                .into_iter()
                .map(|writer| writer.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        });

        let saved = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
        let refused = outcomes
            .iter()
            .filter(|outcome| **outcome == Err(NoteRepositoryError::Conflict))
            .count();
        assert_eq!((saved, refused), (1, WRITERS - 1), "{outcomes:?}");
        note = world.notes.find(note.id)?.ok_or(NoteRepositoryError::NotFound)?;
    }
    assert_eq!(note.revision, 6);
    Ok(())
}
