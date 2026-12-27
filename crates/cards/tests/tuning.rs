#![cfg(test)]

mod common;

use std::collections::BTreeSet;
use std::time::Duration as Took;

use cards::{
    Activation, CardRepository, Cards, Cause, Due, Entry, Interval, Level, LogEntry, MemoryModel, ModelId,
    ModelRepository, Queue, Rating, Scheduler, Tuning, TuningError, TuningOutcome, TuningPolicy, TuningPorts, UnitId,
};
use common::World;
use kernel::SpaceId;
use testkit::{FakeScheduler, FakeTrainer, InMemoryModels};
use time::Duration;

struct Lab {
    world: World,
    models: InMemoryModels,
    trainer: FakeTrainer,
}

impl Lab {
    fn new() -> Self {
        Self {
            world: World::new(),
            models: InMemoryModels::default(),
            trainer: FakeTrainer::default(),
        }
    }

    fn tuning(&self) -> Tuning<'_> {
        Tuning::new(TuningPorts {
            cards: &self.world.repository,
            models: &self.models,
            studies: &self.world.spaces,
            scheduler: &FakeScheduler,
            trainer: &self.trainer,
            clock: &self.world.clock,
            ids: &self.world.ids,
        })
    }

    fn study(&self, name: &str) -> SpaceId {
        self.world.spaces.study(name)
    }

    fn reviews(&self, space: SpaceId, scored: usize) -> UnitId {
        let card = self.world.basic(space, "frente");
        let unit = card.units().next().expect("unit");
        for _ in 0..=scored {
            self.world.answer(space, unit, Rating::Again);
            self.world.pass(Duration::minutes(11));
        }
        unit
    }

    fn evaluate(&self, space: SpaceId) -> TuningOutcome {
        ok(self.tuning().evaluate(space))
    }

    fn active(&self, space: SpaceId) -> (Level, MemoryModel) {
        let version = ok(self.tuning().active(space));
        (version.level, version.model)
    }
}

fn ok<T, E: std::fmt::Display>(outcome: Result<T, E>) -> T {
    match outcome {
        Ok(value) => value,
        Err(error) => panic!("operation: {error}"),
    }
}

fn default_model() -> MemoryModel {
    FakeScheduler.default_model()
}

#[test]
fn estudo_novo() {
    let lab = Lab::new();
    let space = lab.study("Francês");

    assert_eq!(lab.active(space), (Level::Default, default_model()));
}

#[test]
fn estudo_novo_com_modelo_geral() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.general_wins();
    assert!(matches!(lab.evaluate(french), TuningOutcome::Activated(_)));
    let (level, general) = lab.active(french);
    assert_eq!(level, Level::General);

    let ml = lab.study("ML");

    assert_eq!(lab.active(ml), (Level::General, general));
}

#[test]
fn modelo_proprio_de_um_estudo_nao_vale_para_estudo_novo() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.study_wins();
    lab.evaluate(french);
    assert_eq!(lab.active(french).0, Level::Study);

    let ml = lab.study("ML");

    assert_eq!(lab.active(ml), (Level::Default, default_model()));
}

#[test]
fn estudo_que_ja_revisava_nao_passa_ao_geral_sem_avaliacao_propria() {
    let lab = Lab::new();
    let ml = lab.study("ML");
    lab.reviews(ml, 3);
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.general_wins();
    lab.evaluate(french);

    assert_eq!(lab.active(ml), (Level::Default, default_model()));
}

#[test]
fn ajuste_desligado() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.study_wins();
    ok(lab.tuning().set_automatic(french, false));

    assert_eq!(lab.evaluate(french), TuningOutcome::Disabled);
    assert_eq!(lab.active(french), (Level::Default, default_model()));
    assert!(lab.trainer.trials().is_empty());
}

#[test]
fn ajuste_desligado_em_estudo_vazio_nao_adota_um_geral_posterior() {
    let lab = Lab::new();
    let ml = lab.study("ML");
    ok(lab.tuning().set_automatic(ml, false));
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.general_wins();
    lab.evaluate(french);

    assert_eq!(lab.active(ml), (Level::Default, default_model()));
}

#[test]
fn abaixo_dos_minimos_nada_e_treinado_e_o_app_sabe_quantas_faltam() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 74);
    lab.trainer.study_wins();

    assert_eq!(lab.evaluate(french), TuningOutcome::NotEnough { missing: 426 });
    assert_eq!(ok(lab.tuning().missing(french)), 426);
    assert!(lab.trainer.trials().is_empty());
    assert!(ok(lab.tuning().evaluations(french)).is_empty());
}

#[test]
fn os_minimos_sao_cem_de_validacao_e_quatrocentas_de_treino() {
    let policy = TuningPolicy::default();

    assert_eq!((policy.min_training, policy.min_validation), (400, 100));
    assert_eq!(policy.missing(0), 500);
    assert_eq!(policy.missing(499), 1);
    assert_eq!(policy.missing(500), 0);
    assert_eq!(policy.missing(9_000), 0);
}

#[test]
fn resposta_desfeita_e_primeira_resposta_nao_contam() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 10);
    ok(lab.world.cards().undo(cards::Scope::Study(french)));

    assert_eq!(ok(lab.tuning().missing(french)), 491);
}

#[test]
fn nova_avaliacao_so_depois_de_trinta_dias() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.evaluate(french);

    lab.world.pass(Duration::days(30) - Duration::SECOND);
    assert!(matches!(lab.evaluate(french), TuningOutcome::NotDue { .. }));
    assert_eq!(lab.trainer.trials().len(), 1);

    lab.world.pass(Duration::SECOND);
    assert!(matches!(lab.evaluate(french), TuningOutcome::Kept(_)));
    assert_eq!(lab.trainer.trials().len(), 2);
    assert_eq!(ok(lab.tuning().evaluations(french)).len(), 2);
}

#[test]
fn o_prazo_de_um_estudo_nao_segura_o_outro() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    let ml = lab.study("ML");
    lab.reviews(french, 500);
    lab.reviews(ml, 500);

    assert!(matches!(lab.evaluate(french), TuningOutcome::Kept(_)));
    assert!(matches!(lab.evaluate(ml), TuningOutcome::Kept(_)));
}

#[test]
fn o_corte_separa_os_vinte_por_cento_mais_recentes_e_leva_os_outros_estudos() {
    let lab = Lab::new();
    let ml = lab.study("ML");
    let other = lab.reviews(ml, 40);
    let french = lab.study("Francês");
    let unit = lab.reviews(french, 500);
    for _ in 0..3 {
        lab.world.answer(ml, other, Rating::Again);
        lab.world.pass(Duration::minutes(11));
    }

    lab.evaluate(french);

    let trial = lab.trainer.trials().remove(0);
    let history = ok(lab.world.cards().history_of(french, unit));
    assert_eq!(trial.cut, history[401].at);
    assert_eq!(trial.study.iter().map(|s| s.unit).collect::<Vec<_>>(), [unit]);
    assert_eq!(trial.others.iter().map(|s| s.unit).collect::<Vec<_>>(), [other]);
    assert_eq!(trial.study[0].reviews.len(), 501);
    assert_eq!(trial.active, default_model());
    let evaluation = ok(lab.tuning().evaluations(french)).remove(0);
    assert_eq!((evaluation.training, evaluation.validation), (400, 100));
    assert_eq!(evaluation.general_training, 440);
    assert_eq!(evaluation.cut, trial.cut);
}

#[test]
fn melhora_consistente_ativa_o_candidato_e_registra_dados_e_metricas() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.study_wins();

    let TuningOutcome::Activated(evaluation) = lab.evaluate(french) else {
        panic!("not activated");
    };

    let (level, model) = lab.active(french);
    assert_eq!(level, Level::Study);
    assert_eq!(model.parameters, FakeTrainer::FITTED.to_vec());
    assert_eq!(evaluation.activated, Some(model.id.clone()));
    assert_eq!(ok(lab.tuning().evaluations(french)), std::slice::from_ref(&evaluation));
    let activation = ok(lab.tuning().activations(french)).remove(0);
    assert_eq!(activation.cause, Cause::Evaluation);
    assert_eq!(activation.at, evaluation.at);
    assert_eq!(activation.previous.level, Level::Default);
    assert_eq!(lab.trainer.fitted(), [1]);
}

#[test]
fn o_treino_final_do_modelo_geral_usa_todos_os_estudos() {
    let lab = Lab::new();
    let ml = lab.study("ML");
    lab.reviews(ml, 4);
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.general_wins();

    lab.evaluate(french);

    assert_eq!(lab.trainer.fitted(), [2]);
}

#[test]
fn diferenca_que_pode_ser_acaso_mantem_o_ativo_e_fica_registrada() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.better_by_chance();

    let TuningOutcome::Kept(evaluation) = lab.evaluate(french) else {
        panic!("not kept");
    };

    assert_eq!(evaluation.activated, None);
    assert_eq!(lab.active(french), (Level::Default, default_model()));
    assert_eq!(ok(lab.tuning().evaluations(french)), [evaluation]);
    assert!(ok(lab.tuning().activations(french)).is_empty());
    assert!(lab.trainer.fitted().is_empty());
}

#[test]
fn reativar_o_modelo_anterior_mantem_o_historico_de_revisoes() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    let unit = lab.reviews(french, 500);
    lab.trainer.study_wins();
    lab.evaluate(french);
    let (_, first) = lab.active(french);
    lab.world.pass(Duration::days(30));
    lab.evaluate(french);
    assert_ne!(lab.active(french).1.id, first.id);
    let history = ok(lab.world.cards().history_of(french, unit));

    ok(lab.tuning().restore(french, &first.id));

    assert_eq!(lab.active(french), (Level::Study, first));
    assert_eq!(ok(lab.world.cards().history_of(french, unit)), history);
    let ids: Vec<_> = ok(lab.tuning().versions(french))
        .into_iter()
        .map(|v| v.model.id)
        .collect();
    assert_eq!(ids.len(), 3);
    ok(lab.tuning().restore(french, &default_model().id));
    assert_eq!(lab.active(french), (Level::Default, default_model()));
    let causes: Vec<_> = ok(lab.tuning().activations(french))
        .into_iter()
        .map(|a| a.cause)
        .collect();
    assert_eq!(
        causes,
        [Cause::Evaluation, Cause::Evaluation, Cause::Restored, Cause::Restored]
    );
}

#[test]
fn so_se_reativa_um_modelo_do_proprio_estudo() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.study_wins();
    lab.evaluate(french);
    let (_, model) = lab.active(french);
    let ml = lab.study("ML");

    assert_eq!(lab.tuning().restore(ml, &model.id), Err(TuningError::ModelNotFound));
}

#[test]
fn um_treino_que_falha_so_e_tentado_de_novo_no_dia_seguinte() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.reviews(french, 500);
    lab.trainer.fails();

    assert!(lab.tuning().evaluate(french).is_err());
    lab.world.pass(Duration::DAY - Duration::SECOND);
    assert!(matches!(lab.evaluate(french), TuningOutcome::NotDue { .. }));
    assert_eq!(lab.trainer.trials().len(), 1);
    assert!(ok(lab.tuning().evaluations(french)).is_empty());

    lab.world.pass(Duration::SECOND);
    assert!(lab.tuning().evaluate(french).is_err());
    assert_eq!(lab.trainer.trials().len(), 2);
}

#[test]
fn sem_revisoes_suficientes_nada_conta_como_tentativa() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    let unit = lab.reviews(french, 499);
    lab.evaluate(french);

    lab.world.answer(french, unit, Rating::Again);

    assert!(matches!(lab.evaluate(french), TuningOutcome::Kept(_)));
}

struct Scheduled {
    queue: Queue,
    dates: Vec<(UnitId, Due, Interval)>,
    memory: Vec<f32>,
    history: Vec<LogEntry>,
}

impl Lab {
    fn scheduled_cards(&self, space: SpaceId, cards: usize) {
        self.world.limit(space, u32::MAX);
        for number in 0..cards {
            let card = self.world.basic(space, &format!("agendado {number}"));
            let unit = card.units().next().expect("unit");
            let rating = [Rating::Hard, Rating::Good, Rating::Easy, Rating::Again][number % 4];
            self.world.answer(space, unit, rating);
        }
    }

    fn scheduled(&self, space: SpaceId) -> Scheduled {
        let mut states = self.world.repository.states(space).expect("states");
        states.sort_by_key(|(unit, _)| *unit);
        Scheduled {
            queue: self.world.queue(space),
            dates: states
                .iter()
                .map(|(unit, state)| (*unit, state.due, state.interval))
                .collect(),
            memory: states.iter().map(|(_, state)| state.memory.stability).collect(),
            history: self.world.repository.history(space).expect("history"),
        }
    }

    fn models_in_states(&self, space: SpaceId) -> BTreeSet<ModelId> {
        let states = self.world.repository.states(space).expect("states");
        states.into_iter().map(|(_, state)| state.model).collect()
    }

    fn cards_with_models(&self) -> Cards<'_> {
        self.world.cards().with_models(&self.models)
    }

    fn answer_with_models(&self, space: SpaceId, unit: UnitId) -> LogEntry {
        let shown = ok(self.cards_with_models().present(space, unit));
        ok(self
            .cards_with_models()
            .answer(&shown, Rating::Good, Took::from_secs(3)))
    }
}

fn model_of(entry: &LogEntry) -> ModelId {
    match &entry.entry {
        Entry::Answer(answer) => answer.model.clone(),
        Entry::Undo { .. } => panic!("not an answer"),
    }
}

#[test]
fn ativar_e_reverter_atualizam_a_memoria_sem_mudar_a_fila_nem_perder_historico() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.scheduled_cards(french, 300);
    lab.reviews(french, 500);
    lab.world.pass(Duration::days(2));
    let before = lab.scheduled(french);
    assert!(before.queue.items.len() > 100);
    lab.trainer.study_wins();

    lab.evaluate(french);
    let after = lab.scheduled(french);

    let (_, model) = lab.active(french);
    assert_eq!(lab.models_in_states(french), BTreeSet::from([model.id]));
    assert_ne!(after.memory, before.memory);
    assert_eq!(after.queue, before.queue);
    assert_eq!(after.dates, before.dates);
    assert_eq!(after.history, before.history);

    ok(lab.tuning().restore(french, &default_model().id));
    let restored = lab.scheduled(french);

    assert_eq!(lab.models_in_states(french), BTreeSet::from([default_model().id]));
    assert_eq!(restored.memory, before.memory);
    assert_eq!(restored.queue, before.queue);
    assert_eq!(restored.dates, before.dates);
    assert_eq!(restored.history, before.history);
}

#[test]
fn ativacao_interrompida_se_recompoe_na_proxima_abertura() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    lab.scheduled_cards(french, 8);
    let before = lab.scheduled(french);
    let mut version = ok(lab.tuning().active(french));
    let previous = version.clone();
    version.level = Level::Study;
    version.model.id = "falso/interrompido".parse().expect("id");
    version.model.parameters = FakeTrainer::FITTED.to_vec();
    lab.models
        .activate(&Activation {
            space: french,
            at: common::START,
            cause: Cause::Evaluation,
            version: version.clone(),
            previous,
        })
        .expect("recorded before the interruption");
    assert_eq!(lab.models_in_states(french), BTreeSet::from([default_model().id]));

    assert_eq!(ok(lab.tuning().settle_all()), 8);

    assert_eq!(lab.models_in_states(french), BTreeSet::from([version.model.id]));
    let after = lab.scheduled(french);
    assert_ne!(after.memory, before.memory);
    assert_eq!(
        (after.queue, after.dates, after.history),
        (before.queue, before.dates, before.history)
    );
    assert_eq!(ok(lab.tuning().settle_all()), 0);
}

#[test]
fn a_resposta_usa_o_modelo_ativo_do_estudo_e_o_geral_em_estudo_novo() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    let unit = lab.reviews(french, 500);
    lab.trainer.general_wins();
    lab.evaluate(french);
    let (_, general) = lab.active(french);
    let ml = lab.study("ML");
    let card = lab.world.basic(ml, "novo");
    let fresh = card.units().next().expect("unit");

    let shown = ok(lab.cards_with_models().present(ml, fresh));
    assert_ne!(shown.intervals(), ok(lab.world.cards().present(ml, fresh)).intervals());

    assert_eq!(model_of(&lab.answer_with_models(ml, fresh)), general.id);
    assert_eq!(model_of(&lab.answer_with_models(french, unit)), general.id);
    assert_eq!(lab.active(ml).1, general);
}

#[test]
fn desfazer_reconstroi_o_estado_com_o_modelo_ativo() {
    let lab = Lab::new();
    let french = lab.study("Francês");
    let unit = lab.reviews(french, 500);
    lab.trainer.study_wins();
    lab.evaluate(french);
    let (_, model) = lab.active(french);
    let before = lab.world.repository.state(french, unit).expect("state");
    lab.answer_with_models(french, unit);

    ok(lab.cards_with_models().undo(cards::Scope::Study(french)));

    assert_eq!(lab.world.repository.state(french, unit).expect("state"), before);
    assert_eq!(lab.models_in_states(french), BTreeSet::from([model.id]));
}
