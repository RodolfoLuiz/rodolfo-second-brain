#![cfg(test)]

use std::path::PathBuf;
use std::sync::Arc;

use adapter_sqlite::{Database, SqliteNotes, SqliteSpaces};
use adapter_system::{FolderTarget, FsBlobStore, SystemClock, UuidV7Generator};
use app::SpacesReach;
use kernel::{NoteId, SpaceId};
use notes::{ExportReport, Note, NoteDraft, NoteEdit, NoteError, Notes, Overwrite, Ports, attachment_reference};
use rusqlite::Connection;
use spaces::{SpaceKind, Spaces};
use tempfile::TempDir;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsintetica";

struct App {
    spaces: SqliteSpaces,
    notes: SqliteNotes,
    blobs: FsBlobStore,
    ids: UuidV7Generator,
}

impl App {
    fn open(dir: &TempDir) -> Self {
        let database = Database::open(&database(dir)).expect("open");
        Self {
            spaces: database.spaces(),
            notes: database.notes(),
            blobs: FsBlobStore::new(dir.path().join("blobs")),
            ids: UuidV7Generator::new(Arc::new(SystemClock)),
        }
    }

    fn spaces(&self) -> Spaces<'_> {
        Spaces::new(&self.spaces, &self.ids)
    }

    fn notes<'a>(&'a self, reach: &'a SpacesReach<'a>) -> Notes<'a> {
        Notes::new(Ports {
            repository: &self.notes,
            reach,
            blobs: &self.blobs,
            clock: &SystemClock,
            ids: &self.ids,
        })
    }

    fn study(&self, name: &str) -> SpaceId {
        self.spaces().create(SpaceKind::Study, name).expect("study").id
    }

    fn note(&self, space: SpaceId, title: &str, body: &str) -> Note {
        let reach = SpacesReach(self.spaces());
        let draft = NoteDraft { title, body, tags: &[] };
        self.notes(&reach).create(space, draft).expect("create")
    }

    fn targets(&self, id: NoteId) -> Vec<Option<NoteId>> {
        let reach = SpacesReach(self.spaces());
        let links = self.notes(&reach).links(id).expect("links");
        links
            .into_iter()
            .map(|link| link.target.map(|found| found.note.id))
            .collect()
    }

    fn citing(&self, id: NoteId) -> usize {
        let reach = SpacesReach(self.spaces());
        self.notes(&reach).backlinks(id).expect("backlinks").len()
    }
}

fn database(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("brain.db")
}

#[test]
fn texto_e_imagem_continuam_apos_reabrir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = App::open(&dir);
    let space = app.study("ML");
    let note = app.note(space, "Gráficos", "");
    let reach = SpacesReach(app.spaces());
    let attachment = app.notes(&reach).attach_image(note.id, "g.png", PNG).expect("attach");
    let body = attachment_reference(attachment.sha256);
    let edit = NoteEdit {
        body: Some(&body),
        ..NoteEdit::default()
    };
    let saved = app.notes(&reach).save(note.id, 1, edit).expect("save");
    drop(app);

    let app = App::open(&dir);
    let reach = SpacesReach(app.spaces());

    assert_eq!(app.notes(&reach).open(note.id), Ok(saved));
    let (_, bytes) = app.notes(&reach).image(note.id, attachment.sha256).expect("image");
    assert_eq!(bytes, PNG);
}

#[test]
fn falha_ao_gravar_preserva_o_texto_anterior() {
    for table in ["note_link", "note_tag", "attachment"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let app = App::open(&dir);
        let space = app.study("ML");
        let note = app.note(space, "n", "texto anterior [[x]]");
        let reach = SpacesReach(app.spaces());
        let source = app.note(space, "fonte", "");
        let attachment = app.notes(&reach).attach_image(source.id, "g", PNG).expect("attach");
        let sabotage = Connection::open(database(&dir)).expect("raw");
        sabotage
            .execute_batch(&format!(
                "CREATE TRIGGER falha BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;"
            ))
            .expect("trigger");
        let body = format!("texto novo [[y]] {}", attachment_reference(attachment.sha256));
        let edit = NoteEdit {
            body: Some(&body),
            tags: Some(&["t"]),
            ..NoteEdit::default()
        };

        let failed = app.notes(&reach).save(note.id, 1, edit);

        assert!(matches!(failed, Err(NoteError::Repository(_))), "{table}: {failed:?}");
        assert_eq!(app.notes(&reach).open(note.id), Ok(note), "{table}");
        let kept: String = sabotage
            .query_row("SELECT target_title_key FROM note_link", [], |row| row.get(0))
            .expect("link");
        assert_eq!(kept, "x", "{table}");
    }
}

#[test]
fn ligar_citar_desligar_e_religar_no_banco() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = App::open(&dir);
    let ml = app.study("ML");
    let stats = app.study("Estatística");
    let far = app.note(stats, "Média", "");
    app.spaces().link(ml, stats).expect("link");
    let near = app.note(ml, "A", "[[Média]]");
    assert_eq!((app.targets(near.id), app.citing(far.id)), (vec![Some(far.id)], 1));

    app.spaces().unlink(ml, stats).expect("unlink");
    assert_eq!((app.targets(near.id), app.citing(far.id)), (vec![None], 0));
    let reach = SpacesReach(app.spaces());
    let edit = NoteEdit {
        body: Some("[[Média]] salvo desligado"),
        ..NoteEdit::default()
    };
    app.notes(&reach).save(near.id, 1, edit).expect("save");
    let rename = NoteEdit {
        title: Some("Média aritmética"),
        ..NoteEdit::default()
    };
    app.notes(&reach).save(far.id, 1, rename).expect("rename");
    assert_eq!(app.targets(near.id), vec![None]);

    app.spaces().link(ml, stats).expect("relink");
    assert_eq!((app.targets(near.id), app.citing(far.id)), (vec![Some(far.id)], 1));

    app.spaces().archive(stats).expect("archive");
    assert_eq!((app.targets(near.id), app.citing(far.id)), (vec![None], 0));
}

#[test]
fn exportacao_no_disco_com_titulos_problematicos_e_recusa_de_sobrescrita() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = App::open(&dir);
    let space = app.study("ML");
    for title in ["CON", "aux.", "../fora", "Igual", "igual", "a:b*c?", &"é".repeat(200)] {
        app.note(space, title, "corpo");
    }
    let note = app.note(space, "Figura", "");
    let reach = SpacesReach(app.spaces());
    let attachment = app.notes(&reach).attach_image(note.id, "g", PNG).expect("attach");
    let body = attachment_reference(attachment.sha256);
    let edit = NoteEdit {
        body: Some(&body),
        ..NoteEdit::default()
    };
    app.notes(&reach).save(note.id, 1, edit).expect("save");
    let out = dir.path().join("saida");
    let folder = FolderTarget::new(out.clone());

    let report = app.notes(&reach).export(space, &folder, Overwrite::Refuse);

    assert_eq!(
        report,
        Ok(ExportReport {
            notes: 8,
            images: 1,
            documents: 0
        })
    );
    let image = format!("imagens/{}.png", attachment.sha256);
    assert_eq!(std::fs::read(out.join(&image)).expect("image"), PNG);
    assert_eq!(
        std::fs::read_to_string(out.join("Figura.md")).expect("note"),
        format!("![]({image})")
    );
    assert_eq!(std::fs::read_dir(&out).expect("dir").count(), 9);

    std::fs::remove_file(out.join("Figura.md")).expect("remove");
    std::fs::write(out.join("igual.md"), "meu").expect("write");
    let again = app.notes(&reach).export(space, &folder, Overwrite::Refuse);
    assert!(matches!(again, Err(NoteError::Export(_))), "{again:?}");
    assert!(!out.join("Figura.md").exists());
    assert_eq!(std::fs::read_to_string(out.join("igual.md")).expect("kept"), "meu");
}
