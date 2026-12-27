#![cfg(test)]

use kernel::{SpaceId, UuidV7};
use spaces::{SearchScope, Space, SpaceError, SpaceKind, Spaces};
use testkit::{InMemorySpaces, SequentialIds};

#[derive(Default)]
struct World {
    repository: InMemorySpaces,
    ids: SequentialIds,
}

impl World {
    fn spaces(&self) -> Spaces<'_> {
        Spaces::new(&self.repository, &self.ids)
    }

    fn create(&self, kind: SpaceKind, name: &str) -> Space {
        self.spaces().create(kind, name).expect("create")
    }

    fn study(&self, name: &str) -> SpaceId {
        self.create(SpaceKind::Study, name).id
    }

    fn scope(&self, id: SpaceId) -> Vec<SpaceId> {
        self.spaces().search_scope(id).expect("scope").spaces().collect()
    }

    fn link(&self, one: SpaceId, other: SpaceId) {
        self.spaces().link(one, other).expect("link");
    }

    fn find(&self, id: SpaceId) -> Space {
        let all = self.spaces().list().expect("list");
        all.into_iter().find(|space| space.id == id).expect("space")
    }
}

fn missing() -> SpaceId {
    SpaceId::from(UuidV7::from_parts(999_999, [1; 10]))
}

#[test]
fn criar_um_estudo_no_dominio() {
    let world = World::default();

    let french = world.create(SpaceKind::Study, "Francês");

    assert_eq!(
        (french.kind, french.name.as_str(), french.archived),
        (SpaceKind::Study, "Francês", false)
    );
    assert_eq!(world.spaces().list().expect("list"), vec![french.clone()]);
    assert_eq!(world.scope(french.id), vec![french.id]);
}

#[test]
fn nome_repetido_e_recusado() {
    let world = World::default();
    world.study("Álgebra Linear");

    for name in ["Álgebra Linear", "  álgebra linear\t", "ÁLGEBRA LINEAR"] {
        let refused = world.spaces().create(SpaceKind::Study, name);
        assert_eq!(refused, Err(SpaceError::NameTaken), "{name}");
    }
    assert!(SpaceError::NameTaken.to_string().contains("já existe um espaço ativo"));
    assert_eq!(world.spaces().list().expect("list").len(), 1);
}

#[test]
fn nome_repetido_em_outro_tipo_ou_com_outra_grafia_e_aceito() {
    let world = World::default();
    world.study("Álgebra");

    world.create(SpaceKind::Project, "Álgebra");
    world.study("Algebra");
}

#[test]
fn renomear_aplica_a_mesma_regra_de_nomes() {
    let world = World::default();
    let ml = world.study("ML");
    world.study("Straße");

    assert_eq!(world.spaces().rename(ml, " STRASSE "), Err(SpaceError::NameTaken));
    world.spaces().rename(ml, "  ml  ").expect("same space, new casing");
    assert_eq!(world.find(ml).name.as_str(), "ml");
    world.spaces().rename(ml, "Aprendizado").expect("rename");
    assert_eq!(world.find(ml).name.as_str(), "Aprendizado");
    assert_eq!(world.spaces().rename(missing(), "x"), Err(SpaceError::NotFound));
}

#[test]
fn nome_vazio_ou_com_controle_e_recusado() {
    let world = World::default();
    let ml = world.study("ML");

    for name in ["", "   ", "\n\t"] {
        assert_eq!(
            world.spaces().create(SpaceKind::Study, name),
            Err(SpaceError::EmptyName)
        );
        assert_eq!(world.spaces().rename(ml, name), Err(SpaceError::EmptyName));
    }
    assert_eq!(
        world.spaces().create(SpaceKind::Study, "a\nb"),
        Err(SpaceError::InvalidName)
    );
}

#[test]
fn arquivar_um_estudo_sai_do_escopo_sem_apagar() {
    let world = World::default();
    let ml = world.study("ML");
    let statistics = world.study("Estatística");
    world.link(ml, statistics);

    world.spaces().archive(statistics).expect("archive");
    world.spaces().archive(statistics).expect("archive twice");

    assert!(world.find(statistics).archived);
    assert_eq!(world.scope(ml), vec![ml]);
    assert_eq!(world.spaces().search_scope(statistics), Err(SpaceError::Archived));

    world.spaces().reactivate(statistics).expect("reactivate");
    world.spaces().reactivate(statistics).expect("reactivate twice");
    assert_eq!(world.scope(ml), vec![ml, statistics]);
}

#[test]
fn reativar_com_nome_reutilizado_e_recusado() {
    let world = World::default();
    let old = world.study("ML");
    world.spaces().archive(old).expect("archive");
    let new = world.study("ml");

    assert_eq!(world.spaces().reactivate(old), Err(SpaceError::NameTaken));
    assert!(world.find(old).archived);

    world.spaces().rename(old, "ML 2025").expect("rename archived");
    world.spaces().reactivate(old).expect("reactivate");
    assert!(!world.find(new).archived);
}

#[test]
fn ligar_um_projeto_a_um_estudo_amplia_o_escopo() {
    let world = World::default();
    let brain = world.create(SpaceKind::Project, "brain").id;
    let ml = world.study("ML");

    world.link(brain, ml);
    world.link(ml, brain);

    let from_brain = world.spaces().search_scope(brain).expect("scope");
    let from_ml = world.spaces().search_scope(ml).expect("scope");
    assert_eq!(
        (from_brain.origin(), from_brain.linked().collect::<Vec<_>>()),
        (brain, vec![ml])
    );
    assert_eq!(
        (from_ml.origin(), from_ml.linked().collect::<Vec<_>>()),
        (ml, vec![brain])
    );
    assert!(from_ml.contains(brain) && from_ml.contains(ml));
}

#[test]
fn desfazer_a_ligacao() {
    let world = World::default();
    let brain = world.create(SpaceKind::Project, "brain").id;
    let ml = world.study("ML");
    world.link(brain, ml);

    world.spaces().unlink(ml, brain).expect("unlink");
    world.spaces().unlink(ml, brain).expect("unlink twice");

    assert_eq!(world.scope(brain), vec![brain]);
    assert_eq!(world.scope(ml), vec![ml]);
}

#[test]
fn cadeia_de_ligacoes() {
    let world = World::default();
    let [a, b, c] = ["A", "B", "C"].map(|name| world.study(name));
    world.link(a, b);
    world.link(b, c);

    assert_eq!(world.scope(a), vec![a, b]);
    assert!(!world.spaces().search_scope(a).expect("scope").contains(c));
}

#[test]
fn ligacoes_invalidas_sao_recusadas() {
    let world = World::default();
    let ml = world.study("ML");
    let old = world.study("Antigo");
    world.spaces().archive(old).expect("archive");

    assert_eq!(world.spaces().link(ml, ml), Err(SpaceError::SelfLink));
    assert_eq!(world.spaces().link(ml, missing()), Err(SpaceError::NotFound));
    assert_eq!(world.spaces().link(ml, old), Err(SpaceError::Archived));
    assert_eq!(world.spaces().link(old, ml), Err(SpaceError::Archived));
    assert_eq!(world.spaces().search_scope(missing()), Err(SpaceError::NotFound));
    assert_eq!(world.spaces().archive(missing()), Err(SpaceError::NotFound));
    assert_eq!(world.spaces().reactivate(missing()), Err(SpaceError::NotFound));
}

#[test]
fn escopo_de_busca_nao_tem_valor_padrao() {
    trait WithoutDefault<Marker> {
        fn check() {}
    }
    impl<T> WithoutDefault<()> for T {}
    struct HasDefault;
    impl<T: Default> WithoutDefault<HasDefault> for T {}

    <SearchScope as WithoutDefault<_>>::check();
}
