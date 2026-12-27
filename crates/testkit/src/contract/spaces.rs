use std::sync::Barrier;
use std::thread;

use kernel::{IdGenerator, SpaceId};
use spaces::{Space, SpaceKind, SpaceLink, SpaceName, SpaceRepository, SpaceRepositoryError};

use crate::SequentialIds;

type Outcome = Result<(), SpaceRepositoryError>;

#[macro_export]
macro_rules! space_repository_contract {
    ($store:expr) => {
        $crate::space_repository_contract!(
            @cases $store;
            grava_e_le_de_volta,
            identificador_repetido_e_recusado,
            espaco_inexistente,
            nome_ativo_unico_por_tipo,
            nome_de_arquivado_pode_ser_reusado,
            ligacao_simetrica_idempotente_e_removivel,
            ligados_nao_incluem_vizinhos_dos_vizinhos,
            nome_unico_sob_concorrencia
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), ::spaces::SpaceRepositoryError> {
            let (open, _guard) = $store;
            $crate::contract::spaces::$case(&open)
        }
    )+};
}

fn space(ids: &SequentialIds, kind: SpaceKind, name: &str) -> Space {
    let Ok(name) = SpaceName::new(name) else {
        panic!("invalid name in contract: {name}");
    };
    Space {
        id: SpaceId::from(ids.next_id()),
        kind,
        name,
        archived: false,
    }
}

fn study(ids: &SequentialIds, name: &str) -> Space {
    space(ids, SpaceKind::Study, name)
}

fn link(one: &Space, other: &Space) -> SpaceLink {
    let Ok(link) = SpaceLink::new(one.id, other.id) else {
        panic!("invalid link in contract");
    };
    link
}

pub fn grava_e_le_de_volta<R: SpaceRepository>(open: &dyn Fn() -> R) -> Outcome {
    let repository = open();
    let ids = SequentialIds::default();
    let french = study(&ids, "Francês 'B1' — ação");
    let brain = Space {
        archived: true,
        ..space(&ids, SpaceKind::Project, "brain")
    };

    repository.insert(&brain)?;
    repository.insert(&french)?;

    assert_eq!(repository.find(french.id)?, Some(french.clone()));
    assert_eq!(repository.list()?, vec![french.clone(), brain.clone()]);
    assert_eq!(open().list()?, vec![french, brain]);
    Ok(())
}

pub fn identificador_repetido_e_recusado<R: SpaceRepository>(open: &dyn Fn() -> R) -> Outcome {
    let repository = open();
    let ids = SequentialIds::default();
    let first = study(&ids, "ML");
    repository.insert(&first)?;
    let clash = Space {
        id: first.id,
        ..study(&ids, "Outro")
    };

    assert_eq!(repository.insert(&clash), Err(SpaceRepositoryError::DuplicateId));
    assert_eq!(repository.list()?, vec![first]);
    Ok(())
}

pub fn espaco_inexistente<R: SpaceRepository>(open: &dyn Fn() -> R) -> Outcome {
    let repository = open();
    let ids = SequentialIds::default();
    let stored = study(&ids, "ML");
    let absent = study(&ids, "Outro");
    repository.insert(&stored)?;

    assert_eq!(repository.find(absent.id)?, None);
    assert_eq!(repository.update(&absent), Err(SpaceRepositoryError::NotFound));
    let refused = repository.add_link(link(&stored, &absent));
    assert_eq!(refused, Err(SpaceRepositoryError::NotFound));
    assert_eq!(repository.linked(stored.id)?, Vec::new());
    repository.remove_link(link(&stored, &absent))
}

pub fn nome_ativo_unico_por_tipo<R: SpaceRepository>(open: &dyn Fn() -> R) -> Outcome {
    let repository = open();
    let ids = SequentialIds::default();
    let first = study(&ids, "Álgebra");
    let second = study(&ids, "ML");
    repository.insert(&first)?;
    repository.insert(&second)?;
    repository.insert(&space(&ids, SpaceKind::Project, "Álgebra"))?;

    let same = study(&ids, "ÁLGEBRA");
    assert_eq!(repository.insert(&same), Err(SpaceRepositoryError::NameTaken));
    let renamed = Space {
        name: same.name,
        ..second.clone()
    };
    assert_eq!(repository.update(&renamed), Err(SpaceRepositoryError::NameTaken));
    assert_eq!(repository.find(second.id)?, Some(second));
    repository.update(&first)
}

pub fn nome_de_arquivado_pode_ser_reusado<R: SpaceRepository>(open: &dyn Fn() -> R) -> Outcome {
    let repository = open();
    let ids = SequentialIds::default();
    let old = study(&ids, "ML");
    repository.insert(&old)?;
    let archived = Space {
        archived: true,
        ..old.clone()
    };
    repository.update(&archived)?;
    repository.insert(&study(&ids, "ml"))?;

    assert_eq!(repository.update(&old), Err(SpaceRepositoryError::NameTaken));
    assert_eq!(repository.find(old.id)?, Some(archived));
    Ok(())
}

pub fn ligacao_simetrica_idempotente_e_removivel<R: SpaceRepository>(open: &dyn Fn() -> R) -> Outcome {
    let repository = open();
    let ids = SequentialIds::default();
    let a = study(&ids, "A");
    let b = Space {
        archived: true,
        ..study(&ids, "B")
    };
    repository.insert(&a)?;
    repository.insert(&b)?;

    repository.add_link(link(&a, &b))?;
    repository.add_link(link(&b, &a))?;

    assert_eq!(repository.linked(a.id)?, vec![b.clone()]);
    assert_eq!(repository.linked(b.id)?, vec![a.clone()]);

    repository.remove_link(link(&b, &a))?;
    repository.remove_link(link(&b, &a))?;

    assert_eq!(repository.linked(a.id)?, Vec::new());
    assert_eq!(repository.linked(b.id)?, Vec::new());
    Ok(())
}

pub fn ligados_nao_incluem_vizinhos_dos_vizinhos<R: SpaceRepository>(open: &dyn Fn() -> R) -> Outcome {
    let repository = open();
    let ids = SequentialIds::default();
    let [a, b, c, d] = ["A", "B", "C", "D"].map(|name| study(&ids, name));
    for space in [&a, &b, &c, &d] {
        repository.insert(space)?;
    }
    repository.add_link(link(&b, &c))?;
    repository.add_link(link(&a, &b))?;
    repository.add_link(link(&c, &d))?;

    assert_eq!(repository.linked(a.id)?, vec![b.clone()]);
    assert_eq!(repository.linked(b.id)?, vec![a, c]);
    Ok(())
}

pub fn nome_unico_sob_concorrencia<R: SpaceRepository>(open: &dyn Fn() -> R) -> Outcome {
    const WRITERS: usize = 8;
    let ids = SequentialIds::default();

    for round in 0..10 {
        let start = Barrier::new(WRITERS);
        let outcomes: Vec<Outcome> = thread::scope(|scope| {
            let writers: Vec<_> = (0..WRITERS)
                .map(|_| {
                    let repository = open();
                    let candidate = study(&ids, &format!("disputado {round}"));
                    let start = &start;
                    scope.spawn(move || {
                        start.wait();
                        repository.insert(&candidate)
                    })
                })
                .collect();
            writers
                .into_iter()
                .map(|writer| writer.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        });

        let created = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
        let refused = outcomes
            .iter()
            .filter(|outcome| **outcome == Err(SpaceRepositoryError::NameTaken))
            .count();
        assert_eq!((created, refused), (1, WRITERS - 1), "{outcomes:?}");
    }
    assert_eq!(open().list()?.len(), 10);
    Ok(())
}
