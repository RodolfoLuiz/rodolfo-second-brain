#![cfg(test)]

mod common;

use common::{PNG, World};
use kernel::{BlobError, NoteId, SpaceId};
use notes::{
    Document, Entry, ExportError, ExportReport, ExportTarget, NoteDraft, NoteError, Overwrite, TargetError,
    attachment_reference,
};
use testkit::InMemoryExport;

fn export(world: &World, space: SpaceId, folder: &InMemoryExport) -> Result<ExportReport, NoteError> {
    world.notes().export(space, folder, Overwrite::Refuse)
}

fn image(world: &World, note: NoteId, bytes: &[u8]) -> (String, String) {
    let attachment = world.notes().attach_image(note, "f", bytes).expect("attach");
    let path = format!("imagens/{}.png", attachment.sha256);
    (attachment_reference(attachment.sha256), path)
}

#[test]
fn exportar_um_estudo() {
    let world = World::default();
    let ml = world.study("ML");
    let stats = world.study("Estatística");
    let french = world.study("Francês");
    world.spaces.link(ml, stats);
    world.note(stats, "Variância amostral", "segredo ligado");
    let foreign = world.note(french, "Alheia", "segredo alheio");
    let (_, foreign_path) = image(&world, foreign.id, b"\x89PNG\r\n\x1a\nalheia");
    let curve = world.note(ml, "Curva", "");
    let (reference, path) = image(&world, curve.id, PNG);
    let (unused, unused_path) = image(&world, curve.id, b"\x89PNG\r\n\x1a\nsem uso");
    let body = format!("antes {reference} depois [[Variância amostral]]\n`{unused}`\n");
    world.write(curve.id, &body);
    let gone = world.note(ml, "Apagada", "segredo apagado");
    world.notes().trash(gone.id).expect("trash");
    world.note(ml, "Outra", "texto");
    let folder = InMemoryExport::default();

    let report = export(&world, ml, &folder).expect("export");

    assert_eq!(
        report,
        ExportReport {
            notes: 2,
            images: 1,
            documents: 0
        }
    );
    assert_eq!(folder.paths(), ["Curva.md", path.as_str(), "Outra.md"]);
    let linked = body.replacen(&reference, &format!("![]({path})"), 1);
    assert_eq!(folder.text("Curva.md"), Some(linked));
    assert_eq!(folder.read(&path), Some(PNG.to_vec()));
    assert_eq!(folder.text("Outra.md").as_deref(), Some("texto"));
    assert_eq!(folder.read(&unused_path), None);
    assert_eq!(folder.read(&foreign_path), None);
}

#[test]
fn pasta_com_arquivos() {
    let world = World::default();
    let ml = world.study("ML");
    let note = world.note(ml, "Regressão", "novo");
    let (reference, path) = image(&world, note.id, PNG);
    world.write(note.id, &reference);
    world.note(ml, "Primeira", "p");
    let folder = InMemoryExport::default();
    folder.put("regressão.MD", b"antigo");

    let refused = export(&world, ml, &folder);

    let Err(NoteError::Export(ExportError::WouldOverwrite(paths))) = &refused else {
        panic!("{refused:?}");
    };
    assert_eq!(paths.0, ["Regressão.md"]);
    assert!(!format!("{refused:?}").contains("Regress"), "{refused:?}");
    assert_eq!(folder.paths(), ["regressão.MD"]);
    assert_eq!(folder.text("Regressão.md").as_deref(), Some("antigo"));

    let confirmed = world.notes().export(ml, &folder, Overwrite::Confirmed).expect("export");

    assert_eq!(
        confirmed,
        ExportReport {
            notes: 2,
            images: 1,
            documents: 0
        }
    );
    assert_eq!(folder.text("Regressão.md"), Some(format!("![]({path})")));
}

#[test]
fn nomes_de_arquivo_sao_validos_no_windows_e_nao_colidem() {
    let world = World::default();
    let ml = world.study("ML");
    let long = "á".repeat(200);
    let titles = [
        "a/b\\c",
        "../../fora",
        "C:\\Windows",
        "<>:\"?*",
        "CON",
        "nul.txt",
        "Lpt1 .x",
        "COM¹",
        "Console",
        "fim. . .",
        "..",
        "Igual",
        "IGUAL",
        "igual (2)",
        &long,
    ];
    for title in titles {
        world.note(ml, title, "");
    }
    let folder = InMemoryExport::default();

    export(&world, ml, &folder).expect("export");

    let long = format!("{}.md", "á".repeat(120));
    let mut expected = vec![
        "a_b_c.md",
        ".._.._fora.md",
        "C__Windows.md",
        "______.md",
        "_CON.md",
        "_nul.txt.md",
        "_Lpt1 .x.md",
        "_COM¹.md",
        "Console.md",
        "fim.md",
        "nota.md",
        "Igual.md",
        "IGUAL (2).md",
        "igual (2) (2).md",
        &long,
    ];
    expected.sort_by_key(|name| name.to_lowercase());
    assert_eq!(folder.paths(), expected);
}

#[test]
fn tags_vao_no_cabecalho_do_arquivo() {
    let world = World::default();
    let ml = world.study("ML");
    let draft = NoteDraft {
        title: "n",
        body: "corpo",
        tags: &["prova", "a \"b\" \\c"],
    };
    world.notes().create(ml, draft).expect("create");
    let folder = InMemoryExport::default();

    export(&world, ml, &folder).expect("export");

    let expected = "---\ntags:\n  - \"a \\\"b\\\" \\\\c\"\n  - \"prova\"\n---\n\ncorpo";
    assert_eq!(folder.text("n.md").as_deref(), Some(expected));
}

#[test]
fn imagem_perdida_interrompe_antes_de_gravar() {
    let mut world = World::default();
    let ml = world.study("ML");
    let note = world.note(ml, "n", "");
    let (reference, _) = image(&world, note.id, PNG);
    world.write(note.id, &reference);
    world.blobs = testkit::InMemoryBlobs::default();
    let folder = InMemoryExport::default();

    let failed = export(&world, ml, &folder);

    assert_eq!(failed, Err(NoteError::Blob(BlobError::NotFound)));
    assert_eq!(folder.paths(), Vec::<String>::new());
}

fn document(name: &str) -> Document {
    Document {
        folder: "livros".to_owned(),
        name: name.to_owned(),
        body: format!("sobre {name}"),
    }
}

#[test]
fn documentos_vao_para_uma_pasta_propria_com_nomes_validos_e_unicos() {
    let world = World::default();
    let ml = world.study("ML");
    world.note(ml, "Livro", "da nota");
    let folder = InMemoryExport::default();
    let documents = [
        document("Livro"),
        document("livro"),
        document("CON"),
        document("a/b: c?"),
    ];

    let report = world.notes().export_with(ml, &folder, Overwrite::Refuse, &documents);

    assert_eq!(
        report,
        Ok(ExportReport {
            notes: 1,
            images: 0,
            documents: 4
        })
    );
    let expected = [
        "livros/_CON.md",
        "livros/a_b_ c_.md",
        "livros/Livro.md",
        "Livro.md",
        "livros/livro (2).md",
    ];
    let mut found = folder.paths();
    let mut wanted = expected.map(str::to_owned).to_vec();
    found.sort();
    wanted.sort();
    assert_eq!(found, wanted);
    assert_eq!(folder.text("Livro.md").as_deref(), Some("da nota"));
    assert_eq!(folder.text("livros/Livro.md").as_deref(), Some("sobre Livro"));
}

#[derive(Default)]
struct Failing(InMemoryExport);

impl ExportTarget for Failing {
    fn probe(&self, path: &str) -> Result<Entry, TargetError> {
        self.0.probe(path)
    }

    fn write(&self, path: &str, bytes: &[u8], replace: bool) -> Result<(), TargetError> {
        if path.contains("Trava") {
            return Err(TargetError::Io("disco".to_owned()));
        }
        self.0.write(path, bytes, replace)
    }
}

#[test]
fn a_falha_de_um_arquivo_diz_qual_foi_e_quantos_ficaram() {
    let world = World::default();
    let ml = world.study("ML");
    world.note(ml, "Nota", "n");
    let folder = Failing::default();
    let documents = [document("Um"), document("Trava"), document("Dois")];

    let outcome = world.notes().export_with(ml, &folder, Overwrite::Refuse, &documents);

    let Err(NoteError::Export(ExportError::Incomplete {
        path,
        written,
        total,
        cause,
    })) = &outcome
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(path.0, ["livros/Trava.md"]);
    assert_eq!((*written, *total), (2, 4));
    assert_eq!(cause, &TargetError::Io("disco".to_owned()));
    assert_eq!(folder.0.paths().len(), 2);
}
