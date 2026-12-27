use cards::{
    Activation, Candidate, Cause, Comparison, Difference, Evaluation, Level, MemoryModel, ModelRepository,
    ModelRepositoryError, ModelVersion,
};
use kernel::{IdGenerator, SpaceId};
use spaces::{Space, SpaceKind, SpaceName, SpaceRepository};
use time::macros::datetime;
use time::{Duration, OffsetDateTime};

use crate::SequentialIds;

const AT: OffsetDateTime = datetime!(2026-03-10 12:00:00.25 UTC);

type Outcome = Result<(), ModelRepositoryError>;

#[macro_export]
macro_rules! model_repository_contract {
    ($store:expr) => {
        $crate::model_repository_contract!(
            @cases $store;
            o_ajuste_nasce_ligado_e_a_escolha_vale_por_estudo,
            a_tentativa_fica_guardada_por_estudo_sem_criar_avaliacao,
            avaliacao_sem_troca_aceita_o_modelo_padrao_ainda_nao_gravado,
            avaliacao_modelo_e_ativacao_sao_gravados_juntos,
            ativacoes_voltam_na_ordem_de_gravacao_entre_estudos,
            versao_gravada_nao_muda_e_a_recusa_nao_deixa_resto
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), ::cards::ModelRepositoryError> {
            let (open, _guard) = $store;
            $crate::contract::models::$case(&open)
        }
    )+};
}

struct World<M> {
    models: M,
    french: SpaceId,
    ml: SpaceId,
}

fn world<S: SpaceRepository, M: ModelRepository>(open: &dyn Fn() -> (S, M)) -> World<M> {
    let (spaces, models) = open();
    let ids = SequentialIds::default();
    let study = |name: &str| {
        let Ok(name) = SpaceName::new(name) else {
            panic!("invalid space name in contract");
        };
        let space = Space {
            id: SpaceId::from(ids.next_id()),
            kind: SpaceKind::Study,
            name,
            archived: false,
        };
        if let Err(error) = spaces.insert(&space) {
            panic!("contract space: {error}");
        }
        space.id
    };
    World {
        french: study("Francês"),
        ml: study("ML"),
        models,
    }
}

fn version(level: Level, name: &str, scale: f32) -> ModelVersion {
    let Ok(id) = name.parse() else {
        panic!("invalid model id in contract");
    };
    ModelVersion {
        level,
        model: MemoryModel {
            id,
            algorithm: "falso".to_owned(),
            parameters: vec![scale, 0.1234567, -2.5],
        },
    }
}

fn default_version() -> ModelVersion {
    version(Level::Default, "falso/padrao", 1.0)
}

fn evaluation(space: SpaceId, at: OffsetDateTime, activated: Option<&ModelVersion>) -> Evaluation {
    let candidate = |mean: f64| Candidate {
        log_loss: 0.4 + mean,
        difference: Difference {
            mean,
            low: f64::NEG_INFINITY,
            high: f64::INFINITY,
        },
    };
    Evaluation {
        space,
        at,
        cut: at - Duration::days(9),
        training: 400,
        general_training: 900,
        validation: 100,
        active: default_version().model,
        comparison: Comparison {
            active_log_loss: 0.4,
            general: candidate(-0.012_345_678_9),
            study: candidate(0.02),
        },
        activated: activated.map(|version| version.model.id.clone()),
    }
}

fn activation(space: SpaceId, cause: Cause, version: ModelVersion) -> Activation {
    Activation {
        space,
        at: AT,
        cause,
        version,
        previous: default_version(),
    }
}

pub fn o_ajuste_nasce_ligado_e_a_escolha_vale_por_estudo<S: SpaceRepository, M: ModelRepository>(
    open: &dyn Fn() -> (S, M),
) -> Outcome {
    let world = world(open);
    assert!(world.models.automatic(world.french)?);

    world.models.set_automatic(world.french, false)?;
    assert!(!world.models.automatic(world.french)?);
    assert!(world.models.automatic(world.ml)?);

    world.models.set_automatic(world.french, true)?;
    assert!(world.models.automatic(world.french)?);
    Ok(())
}

pub fn a_tentativa_fica_guardada_por_estudo_sem_criar_avaliacao<S: SpaceRepository, M: ModelRepository>(
    open: &dyn Fn() -> (S, M),
) -> Outcome {
    let world = world(open);
    world.models.set_automatic(world.french, false)?;
    assert_eq!(world.models.last_attempt(world.french)?, None);

    world.models.set_last_attempt(world.french, AT)?;
    world.models.set_last_attempt(world.french, AT + Duration::DAY)?;

    assert_eq!(world.models.last_attempt(world.french)?, Some(AT + Duration::DAY));
    assert_eq!(world.models.last_attempt(world.ml)?, None);
    assert!(!world.models.automatic(world.french)?);
    assert_eq!(world.models.evaluations(world.french)?, []);
    Ok(())
}

pub fn avaliacao_sem_troca_aceita_o_modelo_padrao_ainda_nao_gravado<S: SpaceRepository, M: ModelRepository>(
    open: &dyn Fn() -> (S, M),
) -> Outcome {
    let world = world(open);
    let first = evaluation(world.french, AT, None);
    let second = evaluation(world.french, AT + Duration::days(30), None);

    world.models.record(&first, None)?;
    world.models.record(&second, None)?;

    assert_eq!(world.models.evaluations(world.french)?, [first, second]);
    assert_eq!(world.models.evaluations(world.ml)?, []);
    assert_eq!(world.models.activations()?, []);
    Ok(())
}

pub fn avaliacao_modelo_e_ativacao_sao_gravados_juntos<S: SpaceRepository, M: ModelRepository>(
    open: &dyn Fn() -> (S, M),
) -> Outcome {
    let world = world(open);
    let general = version(Level::General, "falso/geral/1", 2.0);
    let evaluation = evaluation(world.french, AT, Some(&general));
    let activation = activation(world.french, Cause::Evaluation, general);

    world.models.record(&evaluation, Some(&activation))?;

    assert_eq!(world.models.evaluations(world.french)?, [evaluation]);
    assert_eq!(world.models.activations()?, [activation]);
    Ok(())
}

pub fn ativacoes_voltam_na_ordem_de_gravacao_entre_estudos<S: SpaceRepository, M: ModelRepository>(
    open: &dyn Fn() -> (S, M),
) -> Outcome {
    let world = world(open);
    let own = version(Level::Study, "falso/estudo/1", 3.0);
    let recorded = [
        activation(world.ml, Cause::Pinned, default_version()),
        activation(world.french, Cause::Evaluation, own.clone()),
        activation(world.ml, Cause::Restored, default_version()),
        activation(world.french, Cause::Restored, own),
    ];

    for one in &recorded {
        world.models.activate(one)?;
    }

    assert_eq!(world.models.activations()?, recorded);
    Ok(())
}

pub fn versao_gravada_nao_muda_e_a_recusa_nao_deixa_resto<S: SpaceRepository, M: ModelRepository>(
    open: &dyn Fn() -> (S, M),
) -> Outcome {
    let world = world(open);
    let first = version(Level::General, "falso/geral/1", 2.0);
    let kept = activation(world.french, Cause::Evaluation, first);
    world.models.activate(&kept)?;
    let changed = version(Level::General, "falso/geral/1", 9.0);

    let clash = activation(world.ml, Cause::Evaluation, changed.clone());
    assert!(world.models.activate(&clash).is_err());
    let evaluation = evaluation(world.ml, AT, Some(&changed));
    assert!(world.models.record(&evaluation, Some(&clash)).is_err());

    assert_eq!(world.models.activations()?, [kept]);
    assert_eq!(world.models.evaluations(world.ml)?, []);
    Ok(())
}
