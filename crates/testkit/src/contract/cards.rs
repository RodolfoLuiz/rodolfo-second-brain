use std::collections::BTreeSet;
use std::sync::Barrier;
use std::thread;
use std::time::Duration;

use cards::{
    Answer, Card, CardContent, CardRepository, CardRepositoryError, CardState, Commit, Due, Entry, Interval,
    LearningStep, LogEntry, MemoryModel, MemoryState, Rating, Retention, Scheduler, StudyDay, StudyOptions, UnitId,
};
use kernel::{CardId, IdGenerator, ReviewId, SourceRef, SpaceId};
use spaces::{Space, SpaceKind, SpaceName, SpaceRepository};
use time::OffsetDateTime;
use time::macros::datetime;

use crate::{FakeScheduler, SequentialIds};

type Outcome = Result<(), CardRepositoryError>;

const NOW: OffsetDateTime = datetime!(2026-03-10 12:00:00.123 UTC);

#[macro_export]
macro_rules! card_repository_contract {
    ($store:expr) => {
        $crate::card_repository_contract!(
            @cases $store;
            card_grava_e_le_de_volta,
            atualizacao_exige_a_revisao_e_nao_muda_origem,
            card_de_outro_estudo_nao_e_alcancado,
            opcoes_do_estudo_gravam_e_leem_de_volta,
            registro_e_estado_sao_gravados_juntos,
            resposta_repetida_ou_card_alterado_sao_conflito,
            respostas_simultaneas_gravam_um_so_registro,
            desfeita_deixa_de_ser_a_ultima_e_o_historico_fica,
            modelo_nao_muda_de_parametros,
            estado_derivado_so_e_salvo_sobre_o_historico_atual
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), ::cards::CardRepositoryError> {
            let (open, _guard) = $store;
            $crate::contract::cards::$case(&open)
        }
    )+};
}

struct World<C> {
    spaces: Box<dyn SpaceRepository>,
    cards: C,
    ids: SequentialIds,
}

fn world<S: SpaceRepository + 'static, C: CardRepository>(open: &dyn Fn() -> (S, C)) -> World<C> {
    let (spaces, cards) = open();
    World {
        spaces: Box::new(spaces),
        cards,
        ids: SequentialIds::default(),
    }
}

impl<C: CardRepository> World<C> {
    fn space(&self, name: &str) -> SpaceId {
        let Ok(name) = SpaceName::new(name) else {
            panic!("invalid space name in contract");
        };
        let space = Space {
            id: SpaceId::from(self.ids.next_id()),
            kind: SpaceKind::Study,
            name,
            archived: false,
        };
        if let Err(error) = self.spaces.insert(&space) {
            panic!("contract space: {error}");
        }
        space.id
    }

    fn card(&self, space: SpaceId) -> Card {
        Card {
            id: CardId::from(self.ids.next_id()),
            space,
            content: CardContent::Reversible {
                front: "frente\r\n$x$".to_owned(),
                back: "verso".to_owned(),
            },
            source: None,
            suspended: false,
            created_at: NOW,
            updated_at: NOW,
            deleted_at: None,
            revision: 1,
        }
    }

    fn stored(&self, space: SpaceId) -> Result<Card, CardRepositoryError> {
        let card = self.card(space);
        self.cards.insert(&card)?;
        Ok(card)
    }

    fn entry(&self, space: SpaceId, unit: UnitId, seq: u64, entry: Entry) -> LogEntry {
        LogEntry {
            id: ReviewId::from(self.ids.next_id()),
            space,
            unit,
            seq,
            at: NOW,
            study_day: day(),
            entry,
        }
    }
}

fn day() -> StudyDay {
    StudyDay::at(NOW, time::UtcOffset::UTC)
}

fn model() -> MemoryModel {
    FakeScheduler.default_model()
}

fn unit(card: &Card) -> UnitId {
    let Some(unit) = card.units().next() else {
        panic!("a card without units");
    };
    unit
}

fn answer(previous: Option<Interval>) -> Entry {
    Entry::Answer(Answer {
        rating: Rating::Good,
        response_time: Duration::from_millis(4321),
        previous,
        interval: Interval::Days(3),
        recall: previous.map(|_| 0.875_431),
        model: model().id,
    })
}

fn state(interval: Interval) -> CardState {
    let due = match interval {
        Interval::Step { seconds } => Due::At(NOW + time::Duration::seconds(seconds.into())),
        Interval::Days(days) => Due::Day(day().plus(days)),
    };
    CardState {
        memory: MemoryState {
            stability: 3.922_134_5,
            difficulty: 3.530_724_3,
            short_stability: 0.000_123_456_78,
        },
        model: model().id,
        last_review: NOW,
        interval,
        due,
    }
}

fn commit<'a>(entry: &'a LogEntry, state: Option<&'a CardState>, model: &'a MemoryModel) -> Commit<'a> {
    Commit {
        entry,
        state,
        model,
        card_revision: None,
    }
}

pub fn card_grava_e_le_de_volta<S: SpaceRepository + 'static, C: CardRepository>(open: &dyn Fn() -> (S, C)) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let first = world.card(space);
    let Ok(source) = SourceRef::repository("0190b8a4-7c2e-7f31-9a4b-000000000001".parse().map_err(storage)?, None)
    else {
        panic!("source");
    };
    let second = Card {
        content: CardContent::Cloze {
            text: "{{c1::a}} {{c2::b}}".to_owned(),
        },
        source: Some(source),
        suspended: true,
        ..world.card(space)
    };
    let third = Card {
        content: CardContent::Basic {
            front: "f".to_owned(),
            back: "v".to_owned(),
        },
        ..world.card(space)
    };
    for card in [&third, &first, &second] {
        world.cards.insert(card)?;
    }

    let reopened = open().1;
    for card in [&first, &second, &third] {
        assert_eq!(reopened.find(space, card.id)?.as_ref(), Some(card));
    }
    assert_eq!(world.cards.insert(&first), Err(CardRepositoryError::DuplicateId));
    assert_eq!(reopened.cards(space)?, vec![first, second, third]);
    Ok(())
}

fn storage(error: kernel::IdError) -> CardRepositoryError {
    CardRepositoryError::Storage(error.to_string())
}

pub fn atualizacao_exige_a_revisao_e_nao_muda_origem<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let original = world.stored(space)?;
    let changed = Card {
        content: CardContent::Basic {
            front: "novo".to_owned(),
            back: "texto".to_owned(),
        },
        source: Some(SourceRef::class(
            "0190b8a4-7c2e-7f31-9a4b-000000000009".parse().map_err(storage)?,
        )),
        suspended: true,
        created_at: NOW + time::Duration::seconds(9),
        updated_at: NOW + time::Duration::seconds(1),
        revision: 2,
        ..original.clone()
    };

    assert_eq!(world.cards.update(&changed, 2), Err(CardRepositoryError::Conflict));
    assert_eq!(world.cards.find(space, original.id)?, Some(original.clone()));
    world.cards.update(&changed, 1)?;
    let expected = Card {
        source: None,
        created_at: NOW,
        ..changed.clone()
    };
    assert_eq!(world.cards.find(space, changed.id)?, Some(expected.clone()));
    let deleted = Card {
        deleted_at: Some(NOW),
        revision: 3,
        ..expected
    };
    world.cards.update(&deleted, 2)?;
    assert_eq!(world.cards.cards(space)?, Vec::new());
    assert_eq!(world.cards.find(space, deleted.id)?, Some(deleted));
    let absent = world.card(space);
    assert_eq!(world.cards.update(&absent, 1), Err(CardRepositoryError::NotFound));
    Ok(())
}

pub fn card_de_outro_estudo_nao_e_alcancado<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    let world = world(open);
    let ml = world.space("ML");
    let stats = world.space("Estatística");
    let original = world.stored(ml)?;
    let target = unit(&original);
    let forged = Card {
        space: stats,
        revision: 2,
        ..original.clone()
    };

    assert_eq!(world.cards.find(stats, original.id)?, None);
    assert_eq!(world.cards.cards(stats)?, Vec::new());
    assert_eq!(world.cards.update(&forged, 1), Err(CardRepositoryError::NotFound));
    let entry = world.entry(stats, target, 1, answer(None));
    let scheduled = state(Interval::Days(3));
    let model = model();
    let stray = world.cards.record(commit(&entry, Some(&scheduled), &model));
    assert_eq!(stray, Err(CardRepositoryError::NotFound));
    let saved = world.cards.save_state(stats, target, 0, &scheduled, &model);
    assert_eq!(saved, Err(CardRepositoryError::NotFound));
    assert_eq!(world.cards.history(stats)?, Vec::new());
    assert_eq!(world.cards.state(ml, target)?, None);
    Ok(())
}

pub fn opcoes_do_estudo_gravam_e_leem_de_volta<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    let world = world(open);
    let ml = world.space("ML");
    let stats = world.space("Estatística");
    let (Ok(retention), Ok(step)) = (Retention::new(0.851), LearningStep::new(time::Duration::minutes(25))) else {
        panic!("options");
    };
    let options = StudyOptions {
        retention,
        new_per_day: 0,
        step,
    };

    assert_eq!(world.cards.options(ml)?, None);
    world.cards.set_options(ml, StudyOptions::default())?;
    world.cards.set_options(ml, options)?;

    assert_eq!(open().1.options(ml)?, Some(options));
    assert_eq!(world.cards.options(stats)?, None);
    Ok(())
}

pub fn registro_e_estado_sao_gravados_juntos<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let target = unit(&world.stored(space)?);
    let model = model();
    let first = world.entry(space, target, 1, answer(None));
    let step = state(Interval::Step { seconds: 600 });
    world.cards.record(commit(&first, Some(&step), &model))?;
    let second = world.entry(space, target, 2, answer(Some(Interval::Step { seconds: 600 })));
    let review = state(Interval::Days(3));
    world.cards.record(commit(&second, Some(&review), &model))?;

    let reopened = open().1;
    assert_eq!(reopened.history(space)?, vec![first.clone(), second.clone()]);
    assert_eq!(reopened.unit_history(space, target)?, vec![first, second.clone()]);
    assert_eq!(reopened.state(space, target)?, Some(review.clone()));
    assert_eq!(reopened.states(space)?, vec![(target, review)]);
    assert_eq!(reopened.introduced(space, day())?, BTreeSet::from([target]));
    assert_eq!(reopened.introduced(space, day().plus(1))?, BTreeSet::new());
    assert_eq!(reopened.latest_answer(&[space])?, Some(second));
    assert_eq!(reopened.latest_answer(&[])?, None);
    Ok(())
}

pub fn resposta_repetida_ou_card_alterado_sao_conflito<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let target = unit(&world.stored(space)?);
    let model = model();
    let scheduled = state(Interval::Days(3));
    let first = world.entry(space, target, 1, answer(None));
    let changed = Commit {
        card_revision: Some(2),
        ..commit(&first, Some(&scheduled), &model)
    };
    assert_eq!(world.cards.record(changed), Err(CardRepositoryError::Conflict));
    let current = Commit {
        card_revision: Some(1),
        ..commit(&first, Some(&scheduled), &model)
    };
    world.cards.record(current)?;

    let again = world.entry(space, target, 1, answer(None));
    let skipped = world.entry(space, target, 3, answer(None));
    for entry in [&again, &skipped] {
        let refused = world.cards.record(commit(entry, None, &model));
        assert_eq!(refused, Err(CardRepositoryError::Conflict));
    }

    assert_eq!(world.cards.history(space)?, vec![first]);
    assert_eq!(world.cards.state(space, target)?, Some(scheduled));
    Ok(())
}

pub fn respostas_simultaneas_gravam_um_so_registro<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    const WRITERS: usize = 8;
    let world = world(open);
    let space = world.space("ML");
    for _ in 0..5 {
        let target = unit(&world.stored(space)?);
        let model = model();
        let scheduled = state(Interval::Days(3));
        let entries: Vec<LogEntry> = (0..WRITERS)
            .map(|_| world.entry(space, target, 1, answer(None)))
            .collect();
        let start = Barrier::new(WRITERS);

        let outcomes: Vec<Outcome> = thread::scope(|scope| {
            let writers: Vec<_> = entries
                .iter()
                .map(|entry| {
                    let (_, repository) = open();
                    let (start, model, scheduled) = (&start, &model, &scheduled);
                    scope.spawn(move || {
                        start.wait();
                        repository.record(commit(entry, Some(scheduled), model))
                    })
                })
                .collect();
            writers
                .into_iter()
                .map(|writer| writer.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        });

        let conflicts = Err(CardRepositoryError::Conflict);
        assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
        assert_eq!(
            outcomes.iter().filter(|outcome| **outcome == conflicts).count(),
            WRITERS - 1
        );
        assert_eq!(world.cards.unit_history(space, target)?.len(), 1);
    }
    Ok(())
}

pub fn desfeita_deixa_de_ser_a_ultima_e_o_historico_fica<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    let world = world(open);
    let ml = world.space("ML");
    let stats = world.space("Estatística");
    let mine = unit(&world.stored(ml)?);
    let theirs = unit(&world.stored(stats)?);
    let model = model();
    let scheduled = state(Interval::Days(3));
    let first = world.entry(ml, mine, 1, answer(None));
    let second = world.entry(stats, theirs, 1, answer(None));
    world.cards.record(commit(&first, Some(&scheduled), &model))?;
    world.cards.record(commit(&second, Some(&scheduled), &model))?;
    assert_eq!(world.cards.latest_answer(&[ml, stats])?, Some(second.clone()));
    assert_eq!(world.cards.latest_answer(&[ml])?, Some(first.clone()));

    let undo = world.entry(stats, theirs, 2, Entry::Undo { answer: second.id });
    world.cards.record(commit(&undo, None, &model))?;

    assert_eq!(world.cards.latest_answer(&[ml, stats])?, Some(first));
    assert_eq!(world.cards.history(stats)?, vec![second, undo]);
    assert_eq!(world.cards.state(stats, theirs)?, None);
    assert_eq!(world.cards.introduced(stats, day())?, BTreeSet::from([theirs]));
    Ok(())
}

pub fn modelo_nao_muda_de_parametros<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let target = unit(&world.stored(space)?);
    let original = model();
    let scheduled = state(Interval::Days(3));
    let first = world.entry(space, target, 1, answer(None));
    world.cards.record(commit(&first, Some(&scheduled), &original))?;
    let altered = MemoryModel {
        parameters: vec![9.0],
        ..original
    };

    let second = world.entry(space, target, 2, answer(None));
    let refused = world.cards.record(commit(&second, None, &altered));

    assert!(matches!(refused, Err(CardRepositoryError::Storage(_))), "{refused:?}");
    assert_eq!(world.cards.history(space)?, vec![first]);
    assert_eq!(world.cards.state(space, target)?, Some(scheduled));
    Ok(())
}

pub fn estado_derivado_so_e_salvo_sobre_o_historico_atual<S: SpaceRepository + 'static, C: CardRepository>(
    open: &dyn Fn() -> (S, C),
) -> Outcome {
    let world = world(open);
    let space = world.space("ML");
    let target = unit(&world.stored(space)?);
    let model = model();
    let scheduled = state(Interval::Days(3));
    let first = world.entry(space, target, 1, answer(None));
    world.cards.record(commit(&first, Some(&scheduled), &model))?;
    let recalculated = state(Interval::Days(8));

    let stale = world.cards.save_state(space, target, 0, &recalculated, &model);
    assert_eq!(stale, Err(CardRepositoryError::Conflict));
    world.cards.save_state(space, target, 1, &recalculated, &model)?;

    assert_eq!(world.cards.state(space, target)?, Some(recalculated));
    assert_eq!(world.cards.history(space)?, vec![first]);
    Ok(())
}
