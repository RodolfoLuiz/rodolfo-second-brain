#![cfg(test)]

use std::collections::BTreeSet;

use kernel::{ClassId, IdError, IdGenerator, NoteId, RepoId, SpaceId, UuidV7};
use testkit::SequentialIds;
use uuid::Uuid;

const V7: &str = "0190b8a4-7c2e-7f31-9a4b-2d6e8f1c5a70";

#[test]
fn ida_e_volta_de_texto_dos_identificadores() {
    let space: SpaceId = V7.parse().expect("space id");
    let note: NoteId = V7.parse().expect("note id");
    let class: ClassId = V7.parse().expect("class id");
    let repo: RepoId = V7.parse().expect("repo id");

    assert_eq!(space.to_string(), V7);
    assert_eq!(note.to_string(), V7);
    assert_eq!(class.to_string(), V7);
    assert_eq!(repo.to_string(), V7);
    assert_eq!(V7.to_uppercase().parse(), Ok(space));
}

#[test]
fn recusa_texto_que_nao_e_uuid_canonico() {
    let simple = V7.replace('-', "");
    let braced = format!("{{{V7}}}");
    let urn = format!("urn:uuid:{V7}");
    let padded = format!(" {V7}");
    for text in ["", "abc", &simple, &braced, &urn, &padded] {
        assert_eq!(text.parse::<SpaceId>(), Err(IdError::Malformed), "{text}");
    }
}

#[test]
fn recusa_uuid_que_nao_e_v7() {
    for text in [
        "00000000-0000-0000-0000-000000000000",
        "ffffffff-ffff-ffff-ffff-ffffffffffff",
        "550e8400-e29b-41d4-a716-446655440000",
        "0190b8a4-7c2e-7f31-1a4b-2d6e8f1c5a70",
    ] {
        assert_eq!(text.parse::<SpaceId>(), Err(IdError::NotVersion7), "{text}");
        let raw = Uuid::parse_str(text).expect("uuid");
        assert_eq!(UuidV7::try_from(raw), Err(IdError::NotVersion7), "{text}");
    }
}

#[test]
fn gerador_falso_produz_ids_v7_distintos_e_em_ordem() {
    let ids = SequentialIds::default();
    let generated: Vec<SpaceId> = (0..300).map(|_| SpaceId::from(ids.next_id())).collect();

    let distinct: BTreeSet<SpaceId> = generated.iter().copied().collect();
    assert_eq!(distinct.into_iter().collect::<Vec<_>>(), generated);
    for id in generated {
        assert_eq!(id.to_string().parse(), Ok(id));
    }
}
