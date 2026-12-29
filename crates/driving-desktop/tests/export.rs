#![cfg(test)]

mod support;

use driving_desktop::export::export_space;
use kernel::SpaceId;
use notes::{ExportError, ExportReport, NoteDraft, NoteError, Notes, Overwrite, Ports};
use reading::{Anchor, Color, CoverImage, CoverType, EpubInfo, Mark, NewMark, Text};
use support::{PNG, World};
use testkit::{FakeClock, InMemoryBlobs, InMemoryExport, InMemoryNotes, SequentialIds};
use time::UtcOffset;
use time::macros::datetime;

struct Desk {
    world: World,
    notes: InMemoryNotes,
    blobs: InMemoryBlobs,
    clock: FakeClock,
    ids: SequentialIds,
}

impl Desk {
    fn new() -> Self {
        Self {
            world: World::new(),
            notes: InMemoryNotes::default(),
            blobs: InMemoryBlobs::default(),
            clock: FakeClock::new(datetime!(2026-12-26 12:00 UTC), UtcOffset::UTC),
            ids: SequentialIds::default(),
        }
    }

    fn notes(&self) -> Notes<'_> {
        Notes::new(Ports {
            repository: &self.notes,
            reach: self.world.spaces.as_ref(),
            blobs: &self.blobs,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    fn book(&self, space: SpaceId, content: &[u8], title: &str, authors: &[&str]) -> kernel::Sha256 {
        let info = EpubInfo {
            title: Some(Text::new(title)),
            authors: authors.iter().map(|author| Text::new(*author)).collect(),
            cover: Some(CoverImage {
                kind: CoverType::Png,
                bytes: PNG.to_vec(),
            }),
            ..EpubInfo::default()
        };
        self.world.inspector.knows(content, Ok(info));
        let added = self.world.library.reading().add(space, "arquivo.epub", content);
        added.expect("book").book.sha256
    }

    fn mark(&self, space: SpaceId, book: kernel::Sha256, at: u32, mark: Mark, texts: (&str, &str, Option<&str>)) {
        let (quote, chapter, note) = texts;
        let cfi = format!("epubcfi(/6/{at}!/4/2/1:0)").parse().expect("cfi");
        let anchor = Anchor::new(cfi, quote, "CONTEXTO ANTES", "CONTEXTO DEPOIS", chapter);
        let new = NewMark {
            mark,
            anchor: &anchor,
            note,
            class: None,
        };
        self.world.library.reading().mark(space, book, new).expect("mark");
    }

    fn export(&self, space: SpaceId, folder: &InMemoryExport) -> ExportReport {
        let notes = self.notes();
        export_space(&notes, &self.world.library, space, folder, Overwrite::Refuse).expect("export")
    }
}

#[test]
fn exportar_marcacoes_dos_livros() {
    let desk = Desk::new();
    let ml = desk.world.spaces.study("ML");
    let stats = desk.world.spaces.study("Estatística");
    let title = "Otimização: teoria e prática";
    let authors = ["Autora Sintética", "Outro Autor"];
    let book = desk.book(ml, b"um", title, &authors);
    desk.book(stats, b"um", title, &authors);
    desk.book(ml, b"sem marcas", "Intocado", &[]);
    let underline = ("segundo trecho", "Capítulo II", None);
    desk.mark(ml, book, 4, Mark::Underline, underline);
    let highlight = ("primeiro trecho", "Capítulo I", Some("minha nota\nem duas linhas"));
    desk.mark(ml, book, 2, Mark::Highlight(Color::Green), highlight);
    desk.mark(ml, book, 8, Mark::Bookmark, ("começo da página", "Capítulo III", None));
    desk.mark(ml, book, 10, Mark::Bookmark, ("", "", Some("marcador anotado")));
    desk.mark(
        stats,
        book,
        6,
        Mark::Underline,
        ("trecho alheio", "X", Some("nota alheia")),
    );
    let folder = InMemoryExport::default();

    let report = desk.export(ml, &folder);

    let path = "livros/Otimização_ teoria e prática - Autora Sintética, Outro Autor.md";
    assert_eq!(
        report,
        ExportReport {
            notes: 0,
            images: 0,
            documents: 1
        }
    );
    assert_eq!(folder.paths(), [path]);
    let expected = "# Otimização: teoria e prática\n\
        \n\
        Autores: Autora Sintética, Outro Autor\n\
        \n\
        ## Realce verde\n\
        \n\
        Capítulo: Capítulo I\n\
        \n\
        > primeiro trecho\n\
        \n\
        Nota:\n\
        \n\
        minha nota\\\n\
        em duas linhas\n\
        \n\
        ## Sublinhado\n\
        \n\
        Capítulo: Capítulo II\n\
        \n\
        > segundo trecho\n\
        \n\
        ## Marcador de página\n\
        \n\
        Capítulo: Capítulo III\n\
        \n\
        > começo da página\n\
        \n\
        ## Marcador de página\n\
        \n\
        Nota:\n\
        \n\
        marcador anotado\n";
    assert_eq!(folder.text(path).as_deref(), Some(expected));
}

#[test]
fn o_texto_com_caracteres_do_markdown_sai_literal() {
    let desk = Desk::new();
    let ml = desk.world.spaces.study("ML");
    let book = desk.book(ml, b"um", "C# *avançado* #", &["_A_"]);
    let quote = "# não é título\n> nem citação\n- nem lista\n1. nem número\n2026) x";
    let note = "a*b* `c` [[d]] <script> x_y _z_ 5$ R&D &amp; |t| ~~s~~\n\n    recuado\nfim\\";
    desk.mark(ml, book, 2, Mark::Underline, (quote, "Cap. [1]", Some(note)));
    let folder = InMemoryExport::default();

    desk.export(ml, &folder);

    let path = "livros/C# _avançado_ # - _A_.md";
    let expected = "# C\\# \\*avançado\\* \\#\n\
        \n\
        Autor: \\_A\\_\n\
        \n\
        ## Sublinhado\n\
        \n\
        Capítulo: Cap. \\[1\\]\n\
        \n\
        > \\# não é título\\\n\
        > \\> nem citação\\\n\
        > \\- nem lista\\\n\
        > 1\\. nem número\\\n\
        > 2026\\) x\n\
        \n\
        Nota:\n\
        \n\
        a\\*b\\* \\`c\\` \\[\\[d\\]\\] \\<script> x_y \\_z\\_ 5\\$ R&D \\&amp; \\|t\\| \\~\\~s\\~\\~\n\
        \n\
        \u{a0}\u{a0}\u{a0}\u{a0}recuado\\\n\
        fim\\\\\n";
    assert_eq!(folder.text(path).as_deref(), Some(expected));
}

#[test]
fn notas_e_marcacoes_so_sao_substituidas_com_confirmacao() {
    let desk = Desk::new();
    let ml = desk.world.spaces.study("ML");
    let book = desk.book(ml, b"um", "Livro", &[]);
    desk.mark(ml, book, 2, Mark::Underline, ("q", "", None));
    let draft = NoteDraft {
        title: "Livro",
        body: "da nota",
        tags: &[],
    };
    desk.notes().create(ml, draft).expect("note");
    let folder = InMemoryExport::default();
    folder.put("livros/Livro.md", b"antigo");
    let notes = desk.notes();

    let refused = export_space(&notes, &desk.world.library, ml, &folder, Overwrite::Refuse);

    let Err(driving_desktop::export::ExportFailure::Notes(NoteError::Export(ExportError::WouldOverwrite(paths)))) =
        &refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(paths.0, ["livros/Livro.md"]);
    assert_eq!(folder.paths(), ["livros/Livro.md"]);
    let confirmed = export_space(&notes, &desk.world.library, ml, &folder, Overwrite::Confirmed);
    assert_eq!(
        confirmed,
        Ok(ExportReport {
            notes: 1,
            images: 0,
            documents: 1
        })
    );
    assert_eq!(folder.text("Livro.md").as_deref(), Some("da nota"));
    assert!(
        folder
            .text("livros/Livro.md")
            .is_some_and(|text| text.contains("## Sublinhado"))
    );
}
