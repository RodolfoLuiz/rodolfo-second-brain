use std::sync::Barrier;
use std::thread;

use kernel::{AnnotationId, Cfi, IdGenerator, Sha256, SpaceId};
use reading::{
    Anchor, Annotation, Book, BookRemoval, BookRepository, BookRepositoryError, Color, Cover, CoverType, Mark, Marks,
    Removal, ShelfBook, StudyBook, Text,
};
use spaces::{Space, SpaceKind, SpaceName, SpaceRepository};
use time::macros::datetime;
use time::{Duration, OffsetDateTime};

use crate::SequentialIds;

type Outcome = Result<(), BookRepositoryError>;

const NOW: OffsetDateTime = datetime!(2026-03-10 12:00:00.123 UTC);

#[macro_export]
macro_rules! book_repository_contract {
    ($store:expr) => {
        $crate::book_repository_contract!(
            @cases $store;
            livro_grava_e_le_de_volta,
            livro_repetido_mantem_o_que_ja_estava_gravado,
            estante_e_posicao_sao_por_estudo,
            marcacao_grava_e_le_de_volta,
            marcacao_exige_o_livro_no_estudo_e_id_novo,
            atualizacao_muda_so_estilo_e_nota,
            marcacao_de_outro_estudo_nao_e_alcancada,
            remocao_de_marcacao_com_nota_exige_confirmacao,
            inclusoes_simultaneas_gravam_um_so_livro,
            remocao_de_livro_confere_a_contagem_e_so_alcanca_o_estudo
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), ::reading::BookRepositoryError> {
            let (open, _guard) = $store;
            $crate::contract::books::$case(&open)
        }
    )+};
}

struct World<B> {
    spaces: Box<dyn SpaceRepository>,
    books: B,
    ids: SequentialIds,
}

fn world<S: SpaceRepository + 'static, B: BookRepository>(open: &dyn Fn() -> (S, B)) -> World<B> {
    let (spaces, books) = open();
    World {
        spaces: Box::new(spaces),
        books,
        ids: SequentialIds::default(),
    }
}

impl<B: BookRepository> World<B> {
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

    fn annotation(&self, space: SpaceId, book: &Book, note: Option<&str>) -> Annotation {
        Annotation {
            id: AnnotationId::from(self.ids.next_id()),
            space,
            book: book.sha256,
            mark: Mark::Highlight(Color::Green),
            anchor: Anchor::new(
                cfi("/6/4"),
                "citação 'é'\r\n  do livro",
                "antes ",
                " depois",
                "Capítulo I",
            ),
            note: note.map(Text::new),
            class: None,
            created_at: NOW,
            updated_at: NOW,
            revision: 1,
        }
    }
}

fn cfi(path: &str) -> Cfi {
    let Ok(cfi) = format!("epubcfi({path})").parse() else {
        panic!("invalid cfi in contract");
    };
    cfi
}

fn book(hash: u8) -> Book {
    Book {
        sha256: Sha256::from_bytes([hash; 32]),
        size: 1234,
        title: Some(Text::new("Dom Casmurro")),
        authors: vec![Text::new("Machado de Assis"), Text::new("Outra Pessoa")],
        language: Some("pt-BR".to_owned()),
        cover: Some(Cover {
            sha256: Sha256::from_bytes([hash.wrapping_add(100); 32]),
            kind: CoverType::Jpeg,
        }),
    }
}

fn study(space: SpaceId, book: &Book, later: i64) -> StudyBook {
    StudyBook {
        space,
        book: book.sha256,
        fallback_title: Text::new("arquivo"),
        position: None,
        added_at: NOW + Duration::milliseconds(later),
    }
}

pub fn livro_grava_e_le_de_volta<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let full = book(2);
    let bare = Book {
        title: None,
        authors: Vec::new(),
        language: None,
        cover: None,
        ..book(1)
    };

    let first = world.books.add(&full, &study(space, &full, 0))?;
    let second = world.books.add(&bare, &study(space, &bare, 1))?;

    let reopened = open().1;
    assert_eq!(
        first,
        ShelfBook {
            book: full.clone(),
            study: study(space, &full, 0)
        }
    );
    assert_eq!(reopened.find(space, full.sha256)?, Some(first.clone()));
    assert_eq!(reopened.shelf(space)?, vec![first, second]);
    assert_eq!(reopened.find(space, book(9).sha256)?, None);
    Ok(())
}

pub fn livro_repetido_mantem_o_que_ja_estava_gravado<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let original = book(1);
    let stored = world.books.add(&original, &study(space, &original, 0))?;
    let changed = Book {
        title: None,
        ..original.clone()
    };
    let again = StudyBook {
        fallback_title: Text::new("outro nome"),
        ..study(space, &original, 5)
    };

    assert_eq!(world.books.add(&changed, &again)?, stored);
    assert_eq!(world.books.shelf(space)?, vec![stored]);
    Ok(())
}

pub fn estante_e_posicao_sao_por_estudo<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let ml = world.space("ML");
    let stats = world.space("Estatística");
    let shared = book(1);
    world.books.add(&shared, &study(ml, &shared, 0))?;

    assert_eq!(world.books.shelf(stats)?, Vec::new());
    assert_eq!(world.books.find(stats, shared.sha256)?, None);
    let missing = world.books.set_position(stats, shared.sha256, &cfi("/6/2"));
    assert_eq!(missing, Err(BookRepositoryError::NotFound));

    world.books.add(&shared, &study(stats, &shared, 1))?;
    world.books.set_position(ml, shared.sha256, &cfi("/6/8"))?;

    let position = |space| -> Result<Option<Cfi>, BookRepositoryError> {
        let found = open().1.find(space, shared.sha256)?;
        Ok(found.and_then(|entry| entry.study.position))
    };
    assert_eq!(position(ml)?, Some(cfi("/6/8")));
    assert_eq!(position(stats)?, None);
    Ok(())
}

pub fn marcacao_grava_e_le_de_volta<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let shared = book(1);
    world.books.add(&shared, &study(space, &shared, 0))?;
    let first = world.annotation(space, &shared, Some("minha nota\nem duas linhas"));
    let second = Annotation {
        mark: Mark::Underline,
        ..world.annotation(space, &shared, None)
    };
    let third = Annotation {
        mark: Mark::Bookmark,
        anchor: Anchor::new(cfi("/6/6"), "", "", "", ""),
        ..world.annotation(space, &shared, None)
    };
    for annotation in [&third, &first, &second] {
        world.books.insert_annotation(annotation)?;
    }

    let reopened = open().1;
    assert_eq!(reopened.annotation(space, first.id)?, Some(first.clone()));
    assert_eq!(reopened.annotations(space, shared.sha256)?, vec![first, second, third]);
    Ok(())
}

pub fn marcacao_exige_o_livro_no_estudo_e_id_novo<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let ml = world.space("ML");
    let stats = world.space("Estatística");
    let shared = book(1);
    world.books.add(&shared, &study(ml, &shared, 0))?;
    let first = world.annotation(ml, &shared, None);
    world.books.insert_annotation(&first)?;

    let stray = world.annotation(stats, &shared, None);
    assert_eq!(
        world.books.insert_annotation(&stray),
        Err(BookRepositoryError::NotFound)
    );
    let clash = Annotation {
        note: Some(Text::new("outra")),
        ..first.clone()
    };
    assert_eq!(
        world.books.insert_annotation(&clash),
        Err(BookRepositoryError::DuplicateId)
    );
    assert_eq!(world.books.annotations(ml, shared.sha256)?, vec![first]);
    Ok(())
}

pub fn atualizacao_muda_so_estilo_e_nota<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let shared = book(1);
    world.books.add(&shared, &study(space, &shared, 0))?;
    let original = world.annotation(space, &shared, None);
    world.books.insert_annotation(&original)?;
    let changed = Annotation {
        mark: Mark::Underline,
        note: Some(Text::new("nota")),
        updated_at: NOW + Duration::seconds(1),
        revision: 2,
        anchor: Anchor::new(cfi("/6/10"), "outra", "", "", ""),
        created_at: NOW + Duration::seconds(9),
        ..original.clone()
    };
    let expected = Annotation {
        anchor: original.anchor.clone(),
        created_at: original.created_at,
        ..changed.clone()
    };

    let stale = world.books.update_annotation(&changed, 2);
    assert_eq!(stale, Err(BookRepositoryError::Conflict));
    assert_eq!(world.books.annotation(space, original.id)?, Some(original));
    world.books.update_annotation(&changed, 1)?;
    assert_eq!(world.books.annotation(space, changed.id)?, Some(expected));
    let absent = world.annotation(space, &shared, None);
    assert_eq!(
        world.books.update_annotation(&absent, 1),
        Err(BookRepositoryError::NotFound)
    );
    Ok(())
}

pub fn marcacao_de_outro_estudo_nao_e_alcancada<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let ml = world.space("ML");
    let stats = world.space("Estatística");
    let shared = book(1);
    world.books.add(&shared, &study(ml, &shared, 0))?;
    world.books.add(&shared, &study(stats, &shared, 1))?;
    let original = world.annotation(ml, &shared, None);
    world.books.insert_annotation(&original)?;
    let forged = Annotation {
        space: stats,
        note: Some(Text::new("invasão")),
        revision: 2,
        ..original.clone()
    };

    assert_eq!(world.books.annotations(stats, shared.sha256)?, Vec::new());
    assert_eq!(world.books.annotation(stats, original.id)?, None);
    let update = world.books.update_annotation(&forged, 1);
    assert_eq!(update, Err(BookRepositoryError::NotFound));
    let removal = world.books.remove_annotation(stats, original.id, true);
    assert_eq!(removal, Err(BookRepositoryError::NotFound));
    assert_eq!(world.books.annotation(ml, original.id)?, Some(original));
    Ok(())
}

pub fn remocao_de_marcacao_com_nota_exige_confirmacao<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let shared = book(1);
    world.books.add(&shared, &study(space, &shared, 0))?;
    let noted = world.annotation(space, &shared, Some("nota"));
    let bare = world.annotation(space, &shared, None);
    world.books.insert_annotation(&noted)?;
    world.books.insert_annotation(&bare)?;

    assert_eq!(
        world.books.remove_annotation(space, noted.id, false)?,
        Removal::KeptForNote
    );
    assert_eq!(world.books.annotation(space, noted.id)?, Some(noted.clone()));
    assert_eq!(world.books.remove_annotation(space, noted.id, true)?, Removal::Removed);
    assert_eq!(world.books.remove_annotation(space, bare.id, false)?, Removal::Removed);
    assert_eq!(world.books.annotations(space, shared.sha256)?, Vec::new());
    Ok(())
}

pub fn remocao_de_livro_confere_a_contagem_e_so_alcanca_o_estudo<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    let world = world(open);
    let ml = world.space("ML");
    let stats = world.space("Estatística");
    let shared = book(1);
    let other = book(2);
    world.books.add(&shared, &study(ml, &shared, 0))?;
    world.books.add(&shared, &study(stats, &shared, 1))?;
    world.books.add(&other, &study(ml, &other, 2))?;
    world.books.set_position(stats, shared.sha256, &cfi("/6/8"))?;
    let noted = world.annotation(ml, &shared, Some("nota"));
    let bare = world.annotation(ml, &shared, None);
    let elsewhere = world.annotation(stats, &shared, Some("outra"));
    let neighbour = world.annotation(ml, &other, None);
    for one in [&noted, &bare, &elsewhere, &neighbour] {
        world.books.insert_annotation(one)?;
    }
    let kept = world.books.find(stats, shared.sha256)?;

    let now = Marks { total: 2, notes: 1 };
    for stale in [
        Marks::default(),
        Marks { total: 2, notes: 0 },
        Marks { total: 1, notes: 1 },
    ] {
        let removal = world.books.remove_book(ml, shared.sha256, stale)?;
        assert_eq!(removal, BookRemoval::Changed(now));
    }
    assert_eq!(world.books.annotations(ml, shared.sha256)?.len(), 2);

    assert_eq!(world.books.remove_book(ml, shared.sha256, now)?, BookRemoval::Removed);
    assert_eq!(world.books.find(ml, shared.sha256)?, None);
    assert_eq!(world.books.annotations(ml, shared.sha256)?, Vec::new());
    assert_eq!(world.books.find(stats, shared.sha256)?, kept);
    assert_eq!(world.books.annotations(stats, shared.sha256)?, vec![elsewhere]);
    assert_eq!(world.books.annotations(ml, other.sha256)?, vec![neighbour]);
    let again = world.books.remove_book(ml, shared.sha256, Marks::default());
    assert_eq!(again, Err(BookRepositoryError::NotFound));
    let readded = world.books.add(&shared, &study(ml, &shared, 3))?;
    assert_eq!((readded.book, readded.study.position), (shared.clone(), None));
    Ok(())
}

pub fn inclusoes_simultaneas_gravam_um_so_livro<S: SpaceRepository + 'static, B: BookRepository>(
    open: &dyn Fn() -> (S, B),
) -> Outcome {
    const WRITERS: usize = 8;
    let world = world(open);
    let space = world.space("ML");
    let shared = book(1);
    let start = Barrier::new(WRITERS);

    let outcomes: Vec<Result<ShelfBook, BookRepositoryError>> = thread::scope(|scope| {
        let writers: Vec<_> = (0..WRITERS)
            .map(|_| {
                let (_, repository) = open();
                let (shared, start) = (&shared, &start);
                scope.spawn(move || {
                    start.wait();
                    repository.add(shared, &study(space, shared, 0))
                })
            })
            .collect();
        writers
            .into_iter()
            .map(|writer| writer.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });

    for outcome in outcomes {
        assert_eq!(outcome?.book, shared);
    }
    assert_eq!(world.books.shelf(space)?.len(), 1);
    Ok(())
}
