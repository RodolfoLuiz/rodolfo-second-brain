#![cfg(test)]

use kernel::{ClassId, IdGenerator, Sha256, SourceRef, SpaceId};
use reading::{
    Anchor, Annotation, Color, Confirmation, CoverImage, CoverType, EpubError, EpubInfo, Location, Mark, Marks,
    NewMark, Ports, Reading, ReadingError, ShelfBook, Text, TitleSource, UNTITLED, locate,
};
use testkit::{FakeClasses, FakeClock, FakeInspector, FakeSpaces, InMemoryBlobs, InMemoryBooks, SequentialIds};
use time::UtcOffset;
use time::macros::datetime;

const BOOK: &[u8] = b"livro sintetico";
const BARE: &[u8] = b"livro sem titulo";

struct World {
    repository: InMemoryBooks,
    spaces: FakeSpaces,
    classes: FakeClasses,
    inspector: FakeInspector,
    blobs: InMemoryBlobs,
    clock: FakeClock,
    ids: SequentialIds,
}

impl Default for World {
    fn default() -> Self {
        let inspector = FakeInspector::default();
        inspector.knows(
            BOOK,
            Ok(EpubInfo {
                title: Some(Text::new("  Dom\nCasmurro ")),
                authors: vec![Text::new("Machado de Assis"), Text::new("  ")],
                language: Some(Text::new("pt-BR")),
                cover: Some(CoverImage {
                    kind: CoverType::Png,
                    bytes: b"capa".to_vec(),
                }),
            }),
        );
        inspector.knows(BARE, Ok(EpubInfo::default()));
        Self {
            repository: InMemoryBooks::default(),
            spaces: FakeSpaces::default(),
            classes: FakeClasses::default(),
            inspector,
            blobs: InMemoryBlobs::default(),
            clock: FakeClock::new(datetime!(2026-03-10 01:30 UTC), UtcOffset::UTC),
            ids: SequentialIds::default(),
        }
    }
}

impl World {
    fn reading(&self) -> Reading<'_> {
        Reading::new(Ports {
            repository: &self.repository,
            studies: &self.spaces,
            classes: &self.classes,
            inspector: &self.inspector,
            blobs: &self.blobs,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    fn add(&self, space: SpaceId) -> ShelfBook {
        self.reading().add(space, "dom.epub", BOOK).expect("add")
    }

    fn mark(&self, space: SpaceId, book: Sha256, mark: Mark, note: Option<&str>) -> Annotation {
        let anchor = anchor("/6/4");
        let new = NewMark {
            mark,
            anchor: &anchor,
            note,
            class: None,
        };
        self.reading().mark(space, book, new).expect("mark")
    }

    fn annotations(&self, space: SpaceId, book: Sha256) -> Vec<Annotation> {
        self.reading().annotations(space, book).expect("annotations")
    }
}

fn anchor(path: &str) -> Anchor {
    let cfi = format!("epubcfi({path})").parse().expect("cfi");
    Anchor::new(cfi, "vindo da cidade", "dessas, ", " para o", "Do título")
}

#[test]
fn adicionar_um_livro_no_dominio() {
    let world = World::default();
    let ml = world.spaces.study("ML");

    let added = world.add(ml);

    assert_eq!(added.title().as_str(), "Dom Casmurro");
    assert_eq!(added.title_source(), TitleSource::Metadata);
    assert_eq!(added.book.authors, vec![Text::new("Machado de Assis")]);
    assert_eq!(added.book.language.as_deref(), Some("pt-BR"));
    assert_eq!(added.book.size, BOOK.len() as u64);
    assert_eq!(world.reading().shelf(ml).expect("shelf"), vec![added.clone()]);
    assert_eq!(world.reading().content(ml, added.book.sha256).expect("content"), BOOK);
    let cover = world.reading().cover(ml, added.book.sha256).expect("cover");
    assert_eq!(cover.map(|cover| cover.bytes), Some(b"capa".to_vec()));
}

#[test]
fn mesmo_livro_em_dois_estudos_guarda_um_unico_arquivo() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let stats = world.spaces.study("Estatística");

    let first = world.add(ml);
    let second = world.add(stats);
    let again = world.add(ml);

    assert_eq!(first.book, second.book);
    assert_eq!(again, first);
    assert_eq!(world.blobs.len(), 2);
    assert_eq!(world.repository.book_count(), 1);
}

#[test]
fn livro_sem_titulo_usa_o_nome_do_arquivo_de_cada_estudo() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let stats = world.spaces.study("Estatística");
    let french = world.spaces.study("Francês");
    let add = |space, name: &str| world.reading().add(space, name, BARE).expect("add");

    let named = add(ml, r"C:\Users\x\Meu  Livro.EPUB");
    let other = add(stats, "pasta/outro.epub");
    let unnamed = add(french, ".epub");

    assert_eq!(
        (named.title().as_str(), named.title_source()),
        ("Meu Livro", TitleSource::FileName)
    );
    assert_eq!(other.title().as_str(), "outro");
    assert_eq!(
        (unnamed.title().as_str(), unnamed.title_source()),
        (UNTITLED, TitleSource::Default)
    );
}

#[test]
fn recusa_nao_altera_a_biblioteca() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    world
        .inspector
        .knows(b"drm", Err(EpubError::Drm(reading::Drm::ReadiumLcp)));

    let broken = world.reading().add(ml, "a.epub", b"qualquer");
    let protected = world.reading().add(ml, "b.epub", b"drm");

    assert_eq!(broken, Err(ReadingError::Epub(EpubError::NotEpub)));
    assert_eq!(
        protected.expect_err("drm").to_string(),
        "o livro é protegido por DRM (Readium LCP) e não pode ser aberto"
    );
    assert!(world.blobs.is_empty());
    assert_eq!(world.repository.book_count(), 0);
}

#[test]
fn livros_so_entram_em_estudos_ativos() {
    let world = World::default();
    let project = world.spaces.project("brain");
    let ml = world.spaces.study("ML");
    world.spaces.archive(ml);
    let unknown = SpaceId::from(kernel::UuidV7::from_parts(7, [7; 10]));
    let add = |space| world.reading().add(space, "a.epub", BOOK);

    assert_eq!(add(project), Err(ReadingError::NotAStudy));
    assert_eq!(add(ml), Err(ReadingError::SpaceArchived));
    assert_eq!(add(unknown), Err(ReadingError::SpaceNotFound));
    assert_eq!(world.reading().shelf(project), Err(ReadingError::NotAStudy));
    assert!(world.blobs.is_empty());
}

#[test]
fn estudo_arquivado_e_somente_leitura() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let mark = world.mark(ml, book, Mark::Underline, Some("nota"));
    world.spaces.archive(ml);
    let reading = world.reading();
    let archived = Err(ReadingError::SpaceArchived);
    let anchor = anchor("/6/8");
    let new = NewMark {
        mark: Mark::Bookmark,
        anchor: &anchor,
        note: None,
        class: None,
    };

    assert_eq!(reading.mark(ml, book, new).map(|_| ()), archived);
    assert_eq!(reading.set_position(ml, book, anchor.cfi()), archived);
    assert_eq!(reading.set_note(ml, mark.id, 1, None).map(|_| ()), archived);
    assert_eq!(reading.restyle(ml, mark.id, 1, Mark::Bookmark).map(|_| ()), archived);
    assert_eq!(reading.remove(ml, mark.id, Confirmation::DeleteNote), archived);
    assert_eq!(world.annotations(ml, book), vec![mark]);
    assert_eq!(reading.content(ml, book).expect("content"), BOOK);
}

#[test]
fn anotacoes_isoladas_no_dominio() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let stats = world.spaces.study("Estatística");
    world.spaces.link(ml, stats);
    let book = world.add(ml).book.sha256;
    world.add(stats);

    let mark = world.mark(ml, book, Mark::Underline, Some("só de ML"));
    world
        .reading()
        .set_position(ml, book, mark.anchor.cfi())
        .expect("position");

    assert_eq!(world.annotations(stats, book), Vec::new());
    assert_eq!(world.reading().open(stats, book).expect("open").study.position, None);
    assert_eq!(
        world.reading().annotation(stats, mark.id),
        Err(ReadingError::AnnotationNotFound)
    );
    assert_eq!(
        world.reading().remove(stats, mark.id, Confirmation::DeleteNote),
        Err(ReadingError::AnnotationNotFound)
    );
    assert_eq!(world.reading().resolve(stats, &mark.source()), Ok(None));
    assert_eq!(world.annotations(ml, book), vec![mark]);
}

#[test]
fn livro_de_outro_estudo_nao_e_alcancado() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let stats = world.spaces.study("Estatística");
    let book = world.add(ml).book.sha256;
    let missing = Err(ReadingError::BookNotFound);

    assert_eq!(world.reading().content(stats, book).map(|_| ()), missing);
    assert_eq!(world.reading().cover(stats, book).map(|_| ()), missing);
    assert_eq!(world.reading().annotations(stats, book).map(|_| ()), missing);
    let anchor = anchor("/6/4");
    let new = NewMark {
        mark: Mark::Underline,
        anchor: &anchor,
        note: None,
        class: None,
    };
    assert_eq!(world.reading().mark(stats, book, new).map(|_| ()), missing);
    assert_eq!(world.reading().set_position(stats, book, anchor.cfi()), missing);
}

#[test]
fn marcacoes_tem_estilo_nota_opcional_e_revisao() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let highlight = world.mark(ml, book, Mark::Highlight(Color::Pink), Some("  \n "));
    assert_eq!((highlight.note.clone(), highlight.revision), (None, 1));

    let noted = world
        .reading()
        .set_note(ml, highlight.id, 1, Some("minha\nnota"))
        .expect("note");
    let restyled = world
        .reading()
        .restyle(ml, highlight.id, 2, Mark::Underline)
        .expect("restyle");

    assert_eq!(noted.note, Some(Text::new("minha\nnota")));
    assert_eq!((restyled.mark, restyled.revision), (Mark::Underline, 3));
    assert_eq!(restyled.note, noted.note);
    assert_eq!(
        world.reading().set_note(ml, highlight.id, 1, None),
        Err(ReadingError::Conflict)
    );
    assert_eq!(world.annotations(ml, book), vec![restyled]);
}

#[test]
fn realce_sem_texto_e_recusado_e_marcador_de_pagina_nao() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let cfi = anchor("/6/4").cfi().clone();
    let empty = Anchor::new(cfi.clone(), " \n", "", "", "");
    let huge = Anchor::new(cfi, &"a".repeat(reading::MAX_QUOTE_CHARS + 1), "", "", "");
    let mark = |mark, anchor| {
        let new = NewMark {
            mark,
            anchor,
            note: None,
            class: None,
        };
        world.reading().mark(ml, book, new).map(|_| ())
    };

    assert_eq!(mark(Mark::Underline, &empty), Err(ReadingError::EmptyQuote));
    assert_eq!(
        mark(Mark::Highlight(Color::Blue), &empty),
        Err(ReadingError::EmptyQuote)
    );
    assert_eq!(mark(Mark::Bookmark, &empty), Ok(()));
    assert_eq!(mark(Mark::Underline, &huge), Err(ReadingError::QuoteTooLong));
}

#[test]
fn remover_marcacao_com_nota_exige_confirmacao_no_dominio() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let noted = world.mark(ml, book, Mark::Underline, Some("nota"));
    let bare = world.mark(ml, book, Mark::Underline, None);

    let refused = world.reading().remove(ml, noted.id, Confirmation::None);

    assert_eq!(refused, Err(ReadingError::NoteWouldBeLost));
    assert_eq!(world.annotations(ml, book).len(), 2);
    world
        .reading()
        .remove(ml, noted.id, Confirmation::DeleteNote)
        .expect("confirmed");
    world.reading().remove(ml, bare.id, Confirmation::None).expect("bare");
    assert_eq!(world.annotations(ml, book), Vec::new());
}

#[test]
fn origem_leva_de_volta_ao_trecho_do_estudo_certo() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let stats = world.spaces.study("Estatística");
    let book = world.add(ml).book.sha256;
    world.add(stats);
    let plain = world.mark(ml, book, Mark::Highlight(Color::Yellow), None);
    let noted = world.mark(ml, book, Mark::Underline, Some("nota"));
    let elsewhere = world.mark(stats, book, Mark::Underline, Some("outra"));
    let source: SourceRef = noted.source().to_string().parse().expect("round trip");

    assert_eq!(plain.source(), source);
    assert_eq!(world.reading().resolve(ml, &source), Ok(Some(noted)));
    assert_eq!(world.reading().resolve(stats, &source), Ok(Some(elsewhere)));
}

#[test]
fn trecho_nao_localizado_preserva_a_anotacao_no_dominio() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let mark = world.mark(ml, book, Mark::Underline, Some("nota"));

    assert_eq!(locate(&["um texto sem a citação"], &mark.anchor), Location::Missing);

    let listed = world.annotations(ml, book);
    assert_eq!(listed, vec![mark]);
    assert_eq!(listed[0].anchor.quote(), "vindo da cidade");
    assert_eq!(listed[0].anchor.chapter(), "Do título");
}

#[test]
fn remover_livro_sem_marcacoes() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;

    assert_eq!(world.reading().marks(ml, book), Ok(Marks::default()));
    world.reading().remove_book(ml, book, Marks::default()).expect("remove");

    assert_eq!(world.reading().shelf(ml), Ok(Vec::new()));
}

#[test]
fn remover_livro_com_marcacoes() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    world.mark(ml, book, Mark::Underline, Some("minha nota"));
    world.mark(ml, book, Mark::Bookmark, None);

    let informed = world.reading().marks(ml, book).expect("marks");
    assert_eq!(informed, Marks { total: 2, notes: 1 });
    let unconfirmed = world.reading().remove_book(ml, book, Marks::default());
    assert_eq!(unconfirmed, Err(ReadingError::MarksChanged(informed)));
    assert_eq!(world.annotations(ml, book).len(), 2);

    world.mark(ml, book, Mark::Underline, None);
    let now = Marks { total: 3, notes: 1 };
    let stale = world.reading().remove_book(ml, book, informed);
    assert_eq!(stale, Err(ReadingError::MarksChanged(now)));
    assert_eq!(world.annotations(ml, book).len(), 3);

    world.reading().remove_book(ml, book, now).expect("confirmed");
    assert_eq!(world.reading().shelf(ml), Ok(Vec::new()));
    let readded = world.add(ml).book.sha256;
    assert_eq!(world.annotations(ml, readded), Vec::new());
}

#[test]
fn livro_usado_em_outro_estudo() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let stats = world.spaces.study("Estatística");
    let book = world.add(ml).book.sha256;
    world.add(stats);
    let place = "epubcfi(/6/8)".parse().expect("cfi");
    world.reading().set_position(stats, book, &place).expect("position");
    world.mark(ml, book, Mark::Underline, None);
    let kept_mark = world.mark(stats, book, Mark::Underline, Some("de estatística"));
    let kept = world.reading().open(stats, book).expect("open");

    let informed = world.reading().marks(ml, book).expect("marks");
    world.reading().remove_book(ml, book, informed).expect("remove");

    assert_eq!(world.reading().shelf(ml), Ok(Vec::new()));
    assert_eq!(world.reading().open(stats, book), Ok(kept));
    assert_eq!(world.annotations(stats, book), vec![kept_mark]);
    assert_eq!(world.reading().content(stats, book), Ok(BOOK.to_vec()));
}

#[test]
fn leitor_de_um_livro_removido_nao_grava_posicao_marcacao_nem_nota() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let open = world.mark(ml, book, Mark::Underline, None);
    let informed = world.reading().marks(ml, book).expect("marks");
    world.reading().remove_book(ml, book, informed).expect("remove");

    let place = "epubcfi(/6/8)".parse().expect("cfi");
    let position = world.reading().set_position(ml, book, &place);
    assert_eq!(position, Err(ReadingError::BookNotFound));
    let anchor = anchor("/6/4");
    let new = NewMark {
        mark: Mark::Underline,
        anchor: &anchor,
        note: Some("tarde demais"),
        class: None,
    };
    assert_eq!(world.reading().mark(ml, book, new), Err(ReadingError::BookNotFound));
    let note = world
        .reading()
        .set_note(ml, open.id, open.revision, Some("tarde demais"));
    assert_eq!(note, Err(ReadingError::AnnotationNotFound));
}

#[test]
fn estudo_arquivado_nao_deixa_remover_livro() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    world.spaces.archive(ml);

    let removal = world.reading().remove_book(ml, book, Marks::default());
    assert_eq!(removal, Err(ReadingError::SpaceArchived));
    assert_eq!(world.reading().shelf(ml).map(|shelf| shelf.len()), Ok(1));
}

#[test]
fn livros_marcados_saem_na_ordem_do_livro() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let stats = world.spaces.study("Estatística");
    let book = world.add(ml).book.sha256;
    world.add(stats);
    world.reading().add(ml, "outro.epub", BARE).expect("unmarked");
    let in_book_order = [
        "epubcfi(/6/2!/4/2,/1:3,/1:9)",
        "epubcfi(/6/2!/4/2,/1:10,/1:20)",
        "epubcfi(/6/2!/4/10,/1:0,/1:2)",
        "epubcfi(/6/4[cap^,um]!/4/2/1:0)",
        "epubcfi(/6/4!/4/2/1:7)",
        "epubcfi(/6/12!/4/2/1:0)",
    ];
    for at in [3, 0, 5, 2, 4, 1] {
        let anchor = Anchor::new(in_book_order[at].parse().expect("cfi"), "q", "", "", "");
        let new = NewMark {
            mark: Mark::Underline,
            anchor: &anchor,
            note: None,
            class: None,
        };
        world.reading().mark(ml, book, new).expect("mark");
    }
    world.mark(stats, book, Mark::Underline, Some("alheia"));

    let marked = world.reading().marked_books(ml).expect("marked");

    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0].book.book.sha256, book);
    let found: Vec<&str> = marked[0].marks.iter().map(|one| one.anchor.cfi().as_str()).collect();
    assert_eq!(found, in_book_order);
}

impl World {
    fn class(&self, study: SpaceId) -> ClassId {
        let class = ClassId::from(self.ids.next_id());
        self.classes.teach(study, class);
        class
    }

    fn mark_in(&self, space: SpaceId, book: Sha256, class: Option<ClassId>) -> Result<Annotation, ReadingError> {
        let anchor = anchor("/6/4");
        let new = NewMark {
            mark: Mark::Underline,
            anchor: &anchor,
            note: Some("nota"),
            class,
        };
        self.reading().mark(space, book, new)
    }

    fn marks_of(&self, space: SpaceId, class: ClassId) -> Vec<Annotation> {
        let marks = self.reading().class_marks(space, class).expect("class marks");
        marks.into_iter().map(|one| one.mark).collect()
    }
}

#[test]
fn mudar_de_aula() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let (first, second) = (world.class(ml), world.class(ml));
    let made = world.mark_in(ml, book, Some(first)).expect("mark");
    assert_eq!(made.class, Some(first));

    let moved = world.reading().assign(ml, made.id, Some(second)).expect("assign");

    assert_eq!(world.marks_of(ml, first), []);
    assert_eq!(world.marks_of(ml, second), std::slice::from_ref(&moved));
    let expected = Annotation {
        class: Some(second),
        ..made.clone()
    };
    assert_eq!(world.annotations(ml, book), [expected]);

    let freed = world.reading().assign(ml, made.id, None).expect("release");
    assert_eq!(freed.class, None);
    assert_eq!(world.marks_of(ml, second), []);
    assert_eq!(world.annotations(ml, book)[0].note, made.note);
}

#[test]
fn aula_de_outro_estudo() {
    let world = World::default();
    let (ml, rl) = (world.spaces.study("ML"), world.spaces.study("RL"));
    let book = world.add(ml).book.sha256;
    let foreign = world.class(rl);
    let made = world.mark_in(ml, book, None).expect("mark");

    assert_eq!(
        world.reading().assign(ml, made.id, Some(foreign)),
        Err(ReadingError::ClassNotFound)
    );
    assert_eq!(world.mark_in(ml, book, Some(foreign)), Err(ReadingError::ClassNotFound));
    assert_eq!(
        world.reading().set_last_book(ml, foreign, book),
        Err(ReadingError::ClassNotFound)
    );
    assert_eq!(world.annotations(ml, book), [made]);
}

#[test]
fn remover_uma_marcacao_vinculada() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let class = world.class(ml);
    let made = world.mark_in(ml, book, Some(class)).expect("mark");
    let kept = world.mark_in(ml, book, Some(class)).expect("mark");

    let removed = world.reading().remove(ml, made.id, Confirmation::DeleteNote);

    assert_eq!(removed, Ok(()));
    assert_eq!(world.annotations(ml, book), std::slice::from_ref(&kept));
    assert_eq!(world.marks_of(ml, class), [kept]);
}

#[test]
fn ultimo_livro_removido_do_estudo() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let class = world.class(ml);
    assert_eq!(world.reading().last_book(ml, class), Ok(None));
    world.reading().set_last_book(ml, class, book).expect("last book");
    assert_eq!(world.reading().last_book(ml, class), Ok(Some(book)));

    world.reading().remove_book(ml, book, Marks::default()).expect("remove");

    assert_eq!(world.reading().last_book(ml, class), Ok(None));
    assert_eq!(
        world.reading().set_last_book(ml, class, book),
        Err(ReadingError::BookNotFound)
    );
}

#[test]
fn estudo_arquivado_mostra_as_marcacoes_da_aula_e_nao_muda_o_vinculo() {
    let world = World::default();
    let ml = world.spaces.study("ML");
    let book = world.add(ml).book.sha256;
    let class = world.class(ml);
    let made = world.mark_in(ml, book, Some(class)).expect("mark");
    world.spaces.archive(ml);

    let reading = world.reading();
    assert_eq!(world.marks_of(ml, class), std::slice::from_ref(&made));
    assert_eq!(reading.assign(ml, made.id, None), Err(ReadingError::SpaceArchived));
    assert_eq!(reading.set_last_book(ml, class, book), Err(ReadingError::SpaceArchived));
}
