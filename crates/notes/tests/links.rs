#![cfg(test)]

mod common;

use common::World;
use notes::{NoteDraft, NoteEdit, NoteError, Overwrite};
use proptest::prelude::*;
use testkit::InMemoryExport;

#[test]
fn ligacao_resolve_ignorando_caixa_e_espacos_e_aceita_texto_alternativo() {
    let world = World::default();
    let ml = world.study("ML");
    let b = world.note(ml, "Regra da cadeia", "");

    let a = world.note(ml, "A", "[[ regra  DA cadeia |a regra]]");

    let link = world.links(a.id).remove(0);
    assert_eq!(link.alias.as_ref().map(notes::Text::as_str), Some("a regra"));
    assert_eq!(link.target.map(|found| found.note.id), Some(b.id));
}

#[test]
fn barra_escapada_em_tabela_separa_o_texto_alternativo() {
    let world = World::default();
    let ml = world.study("ML");
    let b = world.note(ml, "B", "");

    let a = world.note(ml, "A", "| x |\n|---|\n| [[B\\|texto]] |");

    assert_eq!(world.targets(a.id), vec![Some(b.id)]);
}

#[test]
fn codigo_nao_vira_ligacao() {
    let world = World::default();
    let ml = world.study("ML");
    world.note(ml, "B", "");
    let bodies = [
        "`[[B]]`",
        "``a ` [[B]]``",
        "`começa\n[[B]] termina`",
        "```\n[[B]]\n```",
        "```python\nx[[B]]\n```",
        "~~~\n```\n[[B]]\n~~~",
        "````\n```\n[[B]]\n````",
        "texto\n\n    [[B]]\n",
        "> ```\n> [[B]]\n> ```",
        "- item\n\n  ```\n  [[B]]\n  ```",
        "```\n[[B]]",
        "\\[[B]]",
        "[[1,2],[3,4]]",
        "[[\nB]]",
    ];

    for (index, body) in bodies.iter().enumerate() {
        let note = world.note(ml, &format!("caso {index}"), body);
        assert!(world.links(note.id).is_empty(), "{body:?}");
    }
}

#[test]
fn texto_ao_redor_de_codigo_continua_sendo_ligacao() {
    let world = World::default();
    let ml = world.study("ML");
    let b = world.note(ml, "B", "");
    let bodies = [
        "um ` solto e [[B]]",
        "`x` [[B]] `y`",
        "```\ncódigo\n```\n[[B]]",
        "```x``` e [[B]]",
        "- um ` aqui\n- [[B]] e ` ali",
        "- item\n\n    continuação [[B]]",
        "> ```\n> código\n[[B]]",
        "# Título [[B]]",
    ];

    for (index, body) in bodies.iter().enumerate() {
        let note = world.note(ml, &format!("caso {index}"), body);
        assert_eq!(world.targets(note.id), vec![Some(b.id)], "{body:?}");
    }
}

#[test]
fn ligacao_pendente_resolve_ao_criar_renomear_ou_restaurar() {
    let world = World::default();
    let ml = world.study("ML");
    let a = world.note(ml, "A", "[[Criada]] [[Renomeada]] [[Restaurada]]");
    let restored = world.note(ml, "Restaurada", "");
    world.notes().trash(restored.id).expect("trash");
    let renamed = world.note(ml, "Outra", "");
    assert_eq!(world.targets(a.id), vec![None, None, None]);

    let created = world.note(ml, "Criada", "");
    world.rename(renamed.id, "Renomeada");
    world.notes().restore(restored.id).expect("restore");

    assert_eq!(
        world.targets(a.id),
        vec![Some(created.id), Some(renamed.id), Some(restored.id)]
    );
    assert_eq!(world.citing(created.id), vec![a.id]);
}

#[test]
fn ligacao_que_passou_a_resolver_continua_apos_outra_renomeacao() {
    let world = World::default();
    let ml = world.study("ML");
    let a = world.note(ml, "A", "[[Alvo]]");
    let b = world.note(ml, "Alvo", "");

    world.rename(b.id, "Novo nome");

    assert_eq!(world.targets(a.id), vec![Some(b.id)]);
    let c = world.note(ml, "Alvo", "");
    assert_eq!(world.targets(a.id), vec![Some(b.id)]);
    assert_eq!(world.citing(c.id), Vec::new());
}

#[test]
fn nota_trashada_renomeada_antes_mantem_a_ligacao_ao_voltar() {
    let world = World::default();
    let ml = world.study("ML");
    let a = world.note(ml, "A", "[[Alvo]]");
    world.notes().trash(a.id).expect("trash");
    let b = world.note(ml, "Alvo", "");
    world.rename(b.id, "Novo nome");

    world.notes().restore(a.id).expect("restore");

    assert_eq!(world.targets(a.id), vec![Some(b.id)]);
}

#[test]
fn titulos_repetidos_resolvem_para_a_mais_antiga_e_avisam() {
    let world = World::default();
    let ml = world.study("ML");
    let first = world.note(ml, "B", "");
    let second = world.note(ml, "b", "");
    let a = world.note(ml, "A", "[[B]]");

    let found = world.links(a.id).remove(0).target.expect("target");

    assert_eq!(found.note.id, first.id);
    assert_eq!(found.homonyms, vec![second.summary()]);
    assert_eq!(world.citing(first.id), vec![a.id]);
    assert_eq!(world.citing(second.id), Vec::new());

    world.notes().trash(first.id).expect("trash");
    assert_eq!(world.targets(a.id), vec![Some(second.id)]);
    world.notes().restore(first.id).expect("restore");
    assert_eq!(world.targets(a.id), vec![Some(first.id)]);
}

#[test]
fn mesmo_espaco_vem_antes_do_ligado() {
    let world = World::default();
    let ml = world.study("ML");
    let stats = world.study("Estatística");
    world.spaces.link(ml, stats);
    let far = world.note(stats, "Média", "");
    let a = world.note(ml, "A", "[[Média]]");
    assert_eq!(world.targets(a.id), vec![Some(far.id)]);

    let near = world.note(ml, "Média", "");

    let found = world.links(a.id).remove(0).target.expect("target");
    assert_eq!((found.note.id, found.homonyms), (near.id, Vec::new()));
    assert_eq!(world.citing(far.id), Vec::new());
    assert_eq!(world.citing(near.id), vec![a.id]);
}

#[test]
fn ligar_citar_desligar_e_religar_nao_vaza() {
    let world = World::default();
    let ml = world.study("ML");
    let stats = world.study("Estatística");
    let far = world.note(stats, "Média", "");
    let near = world.note(ml, "A", "[[Média]] [[Nada]]");
    let back = world.note(stats, "C", "[[A]]");
    assert_eq!(world.targets(near.id), vec![None, None]);

    world.spaces.link(ml, stats);
    assert_eq!(world.targets(near.id), vec![Some(far.id), None]);
    assert_eq!(world.citing(far.id), vec![near.id]);
    assert_eq!(world.citing(near.id), vec![back.id]);
    world.write(near.id, "[[Média]] [[Nada]] salvo");

    world.spaces.unlink(ml, stats);
    let links = world.links(near.id);
    assert!(links.iter().all(|link| link.target.is_none()), "{links:?}");
    assert_eq!(world.citing(far.id), Vec::new());
    assert_eq!(world.citing(near.id), Vec::new());
    assert_eq!(world.found(ml, "méd"), Vec::new());
    world.write(near.id, "[[Média]] [[Nada]] salvo sem ligação");
    world.rename(far.id, "Média aritmética");
    assert_eq!(world.targets(near.id), vec![None, None]);

    world.spaces.link(ml, stats);
    assert_eq!(world.targets(near.id), vec![Some(far.id), None]);
    assert_eq!(world.citing(far.id), vec![near.id]);
}

#[test]
fn ligacao_nao_e_transitiva() {
    let world = World::default();
    let [a, b, c] = ["A", "B", "C"].map(|name| world.study(name));
    world.spaces.link(a, b);
    world.spaces.link(b, c);
    world.note(c, "Longe", "");

    let note = world.note(a, "N", "[[Longe]]");

    assert_eq!(world.targets(note.id), vec![None]);
}

#[test]
fn notas_de_estudo_arquivado_saem_das_consultas() {
    let world = World::default();
    let ml = world.study("ML");
    let stats = world.study("Estatística");
    world.spaces.link(ml, stats);
    let far = world.note(stats, "Média", "[[A]]");
    let a = world.note(ml, "A", "[[Média]]");

    world.spaces.archive(stats);

    assert_eq!(world.targets(a.id), vec![None]);
    assert_eq!(world.citing(a.id), Vec::new());
    assert_eq!(world.found(stats, ""), Vec::new());
    let draft = NoteDraft {
        title: "nova",
        ..NoteDraft::default()
    };
    assert_eq!(world.notes().create(stats, draft), Err(NoteError::SpaceArchived));
    let edit = NoteEdit {
        body: Some("x"),
        ..NoteEdit::default()
    };
    assert_eq!(world.edit(far.id, edit), Err(NoteError::SpaceArchived));
    assert_eq!(world.notes().trash(far.id), Err(NoteError::SpaceArchived));

    world.spaces.reactivate(stats);
    assert_eq!(world.targets(a.id), vec![Some(far.id)]);
    assert_eq!(world.citing(a.id), vec![far.id]);
}

#[test]
fn localizacao_rapida_nao_sai_do_espaco() {
    let world = World::default();
    let ml = world.study("ML");
    let stats = world.study("Estatística");
    world.spaces.link(ml, stats);
    world.note(stats, "Modelo", "");
    let own = world.note(ml, "Modelo", "");

    assert_eq!(world.found(ml, "model"), vec![own.id]);
}

const FRAGMENTS: [&str; 24] = [
    "[[",
    "]]",
    "[",
    "]",
    "|",
    "\\",
    "`",
    "```",
    "~~~",
    "\n",
    "\n\n",
    "    ",
    "> ",
    "- ",
    "1. ",
    "# ",
    "](",
    "attachment:",
    "é",
    "B",
    " ",
    "\t",
    "\r\n",
    "$",
];

proptest! {
    #[test]
    fn qualquer_markdown_pode_ser_salvo_e_exportado(
        parts in prop::collection::vec(prop::sample::select(FRAGMENTS.to_vec()), 0..40),
        hex in "[0-9a-f]{60,68}",
    ) {
        let world = World::default();
        let ml = world.study("ML");
        let body = format!("{}](attachment:{hex}){}", parts.concat(), parts.concat());

        let note = world.note(ml, "n", &body);

        world.links(note.id);
        let folder = InMemoryExport::default();
        prop_assert!(world.notes().export(ml, &folder, Overwrite::Refuse).is_ok());
        prop_assert_eq!(folder.text("n.md"), Some(body));
    }
}
