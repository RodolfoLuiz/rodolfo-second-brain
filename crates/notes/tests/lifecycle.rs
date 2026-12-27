#![cfg(test)]

mod common;

use common::{PNG, World};
use notes::{
    Author, Binding, BuiltinTemplate, ImageType, LinkTarget, MAX_IMAGE_BYTES, Note, NoteDraft, NoteEdit, NoteError,
    NoteRepository, Tag, TemplateRef, Title,
};
use time::Duration;

fn body(text: &str) -> NoteEdit<'_> {
    NoteEdit {
        body: Some(text),
        ..NoteEdit::default()
    }
}

fn tagged(world: &World, tags: &[&str]) -> Result<Note, NoteError> {
    let draft = NoteDraft {
        title: "n",
        body: "#naoetag",
        tags,
    };
    world.notes().create(world.study("ML"), draft)
}

#[test]
fn tags_explicitas_sao_normalizadas_e_sem_repeticao() {
    let world = World::default();

    let note = tagged(&world, &["  #Álgebra   Linear ", "prova", "álgebra linear", "Prova"]).expect("create");

    let tags: Vec<&str> = note.tags.iter().map(Tag::as_str).collect();
    assert_eq!(tags, ["prova", "Álgebra Linear"]);
}

#[test]
fn tags_invalidas_sao_recusadas() {
    for tag in ["", "  ", "#", "a,b", "a\u{7}b", &"x".repeat(65)] {
        let world = World::default();
        assert_eq!(tagged(&world, &[tag]), Err(NoteError::InvalidTag), "{tag:?}");
    }
}

#[test]
fn titulo_vazio_ou_que_impede_ligacao_e_recusado() {
    let world = World::default();
    let ml = world.study("ML");
    let create = |title: &str| {
        world.notes().create(
            ml,
            NoteDraft {
                title,
                ..NoteDraft::default()
            },
        )
    };

    assert_eq!(create("  "), Err(NoteError::EmptyTitle));
    for title in ["a[b", "a]b", "a|b", "a\nb", &"x".repeat(201)] {
        assert_eq!(create(title), Err(NoteError::InvalidTitle), "{title:?}");
    }
}

#[test]
fn salvar_com_revisao_antiga_nao_sobrescreve() {
    let world = World::default();
    let note = world.note(world.study("ML"), "n", "um");
    world.notes().save(note.id, 1, body("dois")).expect("save");

    for text in ["três", "dois"] {
        assert_eq!(world.notes().save(note.id, 1, body(text)), Err(NoteError::Conflict));
    }

    let stored = world.open(note.id);
    assert_eq!((stored.body.as_str(), stored.revision), ("dois", 2));
}

#[test]
fn salvar_sem_mudanca_nao_cria_revisao_nem_marca_edicao() {
    let world = World::default();
    let ml = world.study("ML");
    let draft = NoteDraft {
        title: "n",
        body: "b",
        tags: &["t"],
    };
    let note = world.notes().create_by_tool(ml, draft).expect("create");
    world.days(1);

    let edit = NoteEdit {
        title: Some("n"),
        body: Some("b"),
        tags: Some(&["t"]),
    };
    let saved = world.notes().save(note.id, 1, edit).expect("save");

    assert_eq!(saved, note);
}

#[test]
fn ferramenta_altera_a_propria_nota_ate_o_usuario_editar() {
    let world = World::default();
    let ml = world.study("ML");
    let draft = NoteDraft {
        title: "Aula",
        body: "v1",
        tags: &[],
    };
    let note = world.notes().create_by_tool(ml, draft).expect("create");

    let updated = world.notes().update_by_tool(ml, note.id, 1, body("v2")).expect("tool");
    assert_eq!((updated.revision, updated.edited_by_user), (2, false));
    let stale = world.notes().update_by_tool(ml, note.id, 1, body("v3"));
    assert_eq!(stale, Err(NoteError::Conflict));

    let edit = NoteEdit {
        tags: Some(&["minha"]),
        ..NoteEdit::default()
    };
    let mine = world.edit(note.id, edit).expect("user");
    assert_eq!((mine.author, mine.edited_by_user), (Author::Tool, true));
    let refused = world.notes().update_by_tool(ml, note.id, mine.revision, body("v3"));
    assert_eq!(refused, Err(NoteError::NotEditableByTool));
    assert_eq!(world.open(note.id), mine);
}

#[test]
fn ferramenta_nao_alcanca_nota_de_outro_espaco() {
    let world = World::default();
    let ml = world.study("ML");
    let french = world.study("Francês");
    world.spaces.link(ml, french);
    let other = world.note(french, "n", "");

    let refused = world.notes().update_by_tool(ml, other.id, 1, body("x"));

    assert_eq!(refused, Err(NoteError::NotFound));
}

#[test]
fn lixeira_vale_ate_antes_de_completar_trinta_dias() {
    let world = World::default();
    let ml = world.study("ML");
    let note = world.note(ml, "n", "");
    world.notes().trash(note.id).expect("trash");
    world.clock.advance(Duration::days(30) - Duration::milliseconds(1));

    assert_eq!(world.notes().purge_expired(), Ok(0));
    assert_eq!(world.notes().trashed(ml).expect("trashed").len(), 1);
    world.notes().restore(note.id).expect("restore");

    world.notes().trash(note.id).expect("trash");
    world.days(30);
    assert_eq!(world.notes().restore(note.id), Err(NoteError::Expired));
    assert_eq!(world.notes().trashed(ml), Ok(Vec::new()));
    assert_eq!(world.notes().purge_expired(), Ok(1));
    assert_eq!(world.notes().restore(note.id), Err(NoteError::NotFound));
}

#[test]
fn expurgo_preserva_nota_de_estudo_arquivado() {
    let world = World::default();
    let ml = world.study("ML");
    let note = world.note(ml, "n", "");
    world.notes().trash(note.id).expect("trash");
    world.spaces.archive(ml);
    world.days(40);

    assert_eq!(world.notes().purge_expired(), Ok(0));
    assert_eq!(world.notes().restore(note.id), Err(NoteError::SpaceArchived));
}

#[test]
fn expurgo_deixa_a_ligacao_pendente_para_outra_nota() {
    let world = World::default();
    let ml = world.study("ML");
    let b = world.note(ml, "B", "");
    let a = world.note(ml, "A", "[[B]]");
    world.notes().trash(b.id).expect("trash");
    world.days(31);
    world.notes().purge_expired().expect("purge");
    assert_eq!(world.targets(a.id), vec![None]);

    let again = world.note(ml, "B", "");

    assert_eq!(world.targets(a.id), vec![Some(again.id)]);
}

#[test]
fn modelos_embutidos_existem_em_todo_espaco_e_os_do_usuario_sao_por_espaco() {
    let world = World::default();
    let ml = world.study("ML");
    let french = world.study("Francês");
    let mine = world
        .notes()
        .create_template(ml, "Resumo", "{{titulo}} em {{data}}; {{outro}}")
        .expect("template");

    let exercises = TemplateRef::Builtin(BuiltinTemplate::Exercises);
    let sheet = world
        .notes()
        .create_from_template(french, "Cap. 2", exercises)
        .expect("builtin");
    assert!(sheet.body.as_str().starts_with("# Cap. 2\nData: 2026-03-10\n"));
    assert!(sheet.body.as_str().contains("## Exercício 1\n**Minha resposta:**"));

    let custom = TemplateRef::Custom(mine.id);
    let note = world.notes().create_from_template(ml, "T", custom).expect("custom");
    assert_eq!(note.body.as_str(), "T em 2026-03-10; {{outro}}");
    let foreign = world.notes().create_from_template(french, "T", custom);
    assert_eq!(foreign, Err(NoteError::TemplateNotFound));
    assert_eq!(world.notes().templates(french), Ok(Vec::new()));
    assert_eq!(world.notes().delete_template(french, mine.id), Err(NoteError::NotFound));
    for name in ["resumo", "minhas NOTAS", "Exercícios"] {
        let refused = world.notes().create_template(ml, name, "");
        assert_eq!(refused, Err(NoteError::TemplateNameTaken), "{name}");
    }
    world.notes().delete_template(ml, mine.id).expect("delete");
    assert_eq!(world.notes().templates(ml), Ok(Vec::new()));
}

#[test]
fn titulo_com_marcador_de_data_nao_e_expandido() {
    let world = World::default();
    let ml = world.study("ML");
    let template = world
        .notes()
        .create_template(ml, "t", "{{titulo}}|{{data}}")
        .expect("template");

    let note = world
        .notes()
        .create_from_template(ml, "{{data}}", TemplateRef::Custom(template.id))
        .expect("create");

    assert_eq!(note.body.as_str(), "{{data}}|2026-03-10");
}

#[test]
fn imagem_e_reconhecida_pelos_bytes() {
    let world = World::default();
    let note = world.note(world.study("ML"), "n", "");
    let accepted: [(&[u8], ImageType); 4] = [
        (PNG, ImageType::Png),
        (b"\xff\xd8\xff\xe0resto", ImageType::Jpeg),
        (b"GIF89aresto", ImageType::Gif),
        (b"RIFF\x00\x00\x00\x00WEBPVP8 ", ImageType::Webp),
    ];
    for (bytes, kind) in accepted {
        let attachment = world.notes().attach_image(note.id, "x", bytes).expect("attach");
        assert_eq!(attachment.media_type, kind);
    }
    let refused: [&[u8]; 5] = [
        b"<svg xmlns='http://www.w3.org/2000/svg'><script/></svg>",
        b"%PDF-1.7",
        b"RIFF\x00\x00\x00\x00WAVE",
        b"\x89PN",
        b"",
    ];
    for bytes in refused {
        let outcome = world.notes().attach_image(note.id, "x.png", bytes);
        assert_eq!(outcome, Err(NoteError::UnsupportedImage), "{bytes:?}");
    }
    let mut huge = PNG.to_vec();
    huge.resize(MAX_IMAGE_BYTES + 1, 0);
    let outcome = world.notes().attach_image(note.id, "x", &huge);
    assert_eq!(outcome, Err(NoteError::ImageTooLarge));
    assert_eq!(world.blobs.len(), 4);
}

#[test]
fn referencia_copiada_so_funciona_no_mesmo_espaco() {
    let world = World::default();
    let ml = world.study("ML");
    let french = world.study("Francês");
    world.spaces.link(ml, french);
    let origin = world.note(ml, "origem", "");
    let attachment = world.notes().attach_image(origin.id, "x", PNG).expect("attach");
    let reference = notes::attachment_reference(attachment.sha256);

    let sibling = world.note(ml, "irmã", &reference);
    let foreign = world.note(french, "alheia", &reference);

    assert!(world.notes().image(sibling.id, attachment.sha256).is_ok());
    let refused = world.notes().image(foreign.id, attachment.sha256);
    assert_eq!(refused, Err(NoteError::ImageNotFound));
}

#[test]
fn debug_e_erros_nao_levam_texto_da_nota() {
    let world = World::default();
    let ml = world.study("ML");
    let draft = NoteDraft {
        title: "zzztitulo",
        body: "zzzcorpo [[zzzalvo|zzzapelido]]",
        tags: &["zzztag"],
    };
    let note = world.notes().create(ml, draft).expect("create");
    world
        .notes()
        .attach_image(note.id, "zzzarquivo.png", PNG)
        .expect("attach");
    let template = world
        .notes()
        .create_template(ml, "zzzmodelo", "zzzsecoes")
        .expect("template");

    let binding = Binding {
        source: note.id,
        title: Title::new("zzzalvo").expect("title"),
        target: LinkTarget {
            note: note.id,
            space: ml,
        },
    };
    let shown = format!(
        "{note:?} {:?} {:?} {:?} {template:?} {binding:?}",
        world.links(note.id),
        world.notes().list(ml),
        world.repository.links(note.id)
    );

    assert!(!shown.contains("zzz"), "{shown}");
}

#[test]
fn an_image_is_read_by_the_study_that_holds_it_and_by_no_other() {
    let world = World::default();
    let ml = world.study("ML");
    let french = world.study("Francês");
    let note = world.note(ml, "Célula", "");
    let attachment = world.notes().attach_image(note.id, "x", PNG).expect("attach");

    let (_, bytes) = world.notes().image_in_space(ml, attachment.sha256).expect("image");
    assert_eq!(bytes, PNG);
    let outcome = world.notes().image_in_space(french, attachment.sha256);
    assert_eq!(outcome.err(), Some(NoteError::ImageNotFound));
}
