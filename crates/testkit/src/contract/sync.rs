use std::time::Duration;

use cards::{
    Card, CardContent, CardDraft, DraftRecord, DraftRepository, DraftRepositoryError, DraftState, Shelf, Ticket,
};
use kernel::{CardId, DraftId, IdGenerator, NoteId, Sha256, SourceRef, SpaceId, SyncRunId};
use spaces::{Space, SpaceKind, SpaceName, SpaceRepository};
use sync::{Claim, ExcerptRef, Failure, JobState, MAX_ATTEMPTS, NewItem, QueueError, Release, SyncRepository, Task};
use time::OffsetDateTime;
use time::macros::datetime;

use crate::SequentialIds;

const NOW: OffsetDateTime = datetime!(2026-03-10 12:00:00.123 UTC);
const LEASE: Duration = Duration::from_secs(360);

#[macro_export]
macro_rules! sync_repository_contract {
    ($store:expr) => {
        $crate::sync_repository_contract!(
            @cases $store;
            rascunho_avulso_grava_e_le_de_volta,
            aprovar_grava_card_e_rascunho_juntos,
            rascunho_decidido_ou_de_outro_estudo_nao_muda,
            fila_entrega_na_ordem_e_uma_vez_so,
            rascunhos_da_tarefa_so_aparecem_quando_ela_termina,
            falha_apaga_o_que_a_tentativa_preparou,
            concessao_vencida_passa_a_outro_e_o_antigo_perde,
            tarefa_abandonada_varias_vezes_espera_o_usuario,
            cancelar_e_retomar,
            enfileirar_pula_o_que_esta_feito_ou_em_andamento,
            estudos_nao_se_misturam,
            parar_uma_execucao_nao_toca_em_outra_em_andamento,
            os_concluidos_sao_listados_por_estudo
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() {
            let (open, _guard) = $store;
            $crate::contract::sync::$case(&open)
        }
    )+};
}

fn ok<T, E: std::fmt::Debug>(outcome: Result<T, E>) -> T {
    match outcome {
        Ok(value) => value,
        Err(error) => panic!("contract: {error:?}"),
    }
}

struct World<Q, D> {
    spaces: Box<dyn SpaceRepository>,
    queue: Q,
    drafts: D,
    ids: SequentialIds,
}

type Open<'a, S, Q, D> = &'a dyn Fn() -> (S, Q, D);

fn world<S: SpaceRepository + 'static, Q: SyncRepository, D: DraftRepository>(open: Open<'_, S, Q, D>) -> World<Q, D> {
    let (spaces, queue, drafts) = open();
    World {
        spaces: Box::new(spaces),
        queue,
        drafts,
        ids: SequentialIds::default(),
    }
}

fn front(shelf_drafts: &[CardDraft]) -> Vec<String> {
    let mut found: Vec<String> = shelf_drafts
        .iter()
        .map(|draft| match draft.content() {
            CardContent::Basic { front, .. } => front.clone(),
            _ => String::new(),
        })
        .collect();
    found.sort();
    found
}

impl<Q: SyncRepository, D: DraftRepository> World<Q, D> {
    fn space(&self, name: &str) -> SpaceId {
        let space = Space {
            id: SpaceId::from(self.ids.next_id()),
            kind: SpaceKind::Study,
            name: ok(SpaceName::new(name)),
            archived: false,
        };
        ok(self.spaces.insert(&space));
        space.id
    }

    fn excerpt(&self) -> ExcerptRef {
        ExcerptRef {
            source: SourceRef::note(NoteId::from(self.ids.next_id())),
            hash: Sha256::from_bytes([9; 32]),
        }
    }

    fn item(&self, excerpt: &ExcerptRef) -> NewItem {
        NewItem {
            item: self.ids.next_id().into(),
            job: self.ids.next_id().into(),
            excerpt: excerpt.clone(),
        }
    }

    fn enqueue(&self, space: SpaceId, excerpts: &[ExcerptRef]) -> (SyncRunId, usize) {
        let run = SyncRunId::from(self.ids.next_id());
        let items: Vec<NewItem> = excerpts.iter().map(|excerpt| self.item(excerpt)).collect();
        (run, ok(self.queue.enqueue(space, run, &items, NOW)))
    }

    fn claim(&self, space: SpaceId, run: SyncRunId, after: Duration) -> Option<Claim> {
        ok(self.queue.claim(space, run, NOW + after, LEASE))
    }

    fn start(&self, space: SpaceId, run: SyncRunId) -> Claim {
        match self.claim(space, run, Duration::ZERO) {
            Some(claim) => claim,
            None => panic!("contract: no task to claim"),
        }
    }

    fn draft(&self, space: SpaceId, question: &str, ticket: Option<Ticket>) -> CardDraft {
        let content = CardContent::Basic {
            front: question.to_owned(),
            back: "r\r\n$x$".to_owned(),
        };
        CardDraft::restore(DraftRecord {
            id: DraftId::from(self.ids.next_id()),
            space,
            state: DraftState::Proposed,
            proposed: content.clone(),
            content,
            source: SourceRef::note(NoteId::from(self.ids.next_id())),
            excerpt: ticket.map(|_| Sha256::from_bytes([9; 32])),
            ticket,
            card: None,
            created_at: NOW,
            updated_at: NOW,
            revision: 1,
        })
    }

    fn add(&self, draft: &CardDraft) -> Result<(), DraftRepositoryError> {
        self.drafts.add(draft.space(), &mut |_| vec![draft.clone()])
    }

    fn complete(&self, claim: &Claim, drafts: &[CardDraft]) -> Result<(), QueueError> {
        self.queue.complete(claim, NOW, &mut |_| drafts.to_vec())
    }

    fn shelf(&self, space: SpaceId) -> Shelf {
        ok(self.drafts.shelf(space))
    }

    fn visible(&self, space: SpaceId) -> Vec<String> {
        front(&ok(self.drafts.drafts(space)))
    }

    fn tasks(&self, space: SpaceId, run: SyncRunId) -> Vec<Task> {
        ok(self.queue.run(space, run)).tasks
    }

    fn states(&self, space: SpaceId, run: SyncRunId) -> Vec<(JobState, Option<Failure>)> {
        let tasks = self.tasks(space, run);
        tasks.iter().map(|task| (task.state, task.failure)).collect()
    }
}

macro_rules! case {
    ($name:ident, $world:ident, $body:block) => {
        pub fn $name<S: SpaceRepository + 'static, Q: SyncRepository, D: DraftRepository>(open: Open<'_, S, Q, D>) {
            let $world = world(open);
            $body
        }
    };
}

case!(os_concluidos_sao_listados_por_estudo, world, {
    let ml = world.space("ML");
    let french = world.space("Francês");
    let excerpts = [world.excerpt(), world.excerpt(), world.excerpt()];
    let (run, _) = world.enqueue(ml, &excerpts);
    world.enqueue(french, &[world.excerpt()]);
    assert_eq!(ok(world.queue.done(ml)), []);

    let first = world.start(ml, run);
    ok(world.complete(&first, &[]));
    world.start(ml, run);

    assert_eq!(ok(world.queue.done(ml)), std::slice::from_ref(&excerpts[0]));
    assert_eq!(ok(world.queue.done(french)), []);
});

case!(rascunho_avulso_grava_e_le_de_volta, world, {
    let ml = world.space("ML");
    let draft = world.draft(ml, "a?", None);

    ok(world.add(&draft));

    assert_eq!(ok(world.drafts.find(ml, draft.id())), Some(draft.clone()));
    assert_eq!(ok(world.drafts.drafts(ml)), std::slice::from_ref(&draft));
    assert_eq!(world.add(&draft), Err(DraftRepositoryError::DuplicateId));
    let mut edited = draft.clone();
    ok(edited.edit(
        CardContent::Cloze {
            text: "{{c1::x}}".to_owned(),
        },
        NOW,
    ));
    ok(world.drafts.save(&edited, 1));
    assert_eq!(ok(world.drafts.find(ml, draft.id())), Some(edited.clone()));
    assert_eq!(world.drafts.save(&edited, 1), Err(DraftRepositoryError::Conflict));
});

case!(aprovar_grava_card_e_rascunho_juntos, world, {
    let ml = world.space("ML");
    let draft = world.draft(ml, "a?", None);
    ok(world.add(&draft));
    let mut record = draft.record().clone();
    let card = Card {
        id: CardId::from(world.ids.next_id()),
        space: ml,
        content: draft.content().clone(),
        source: Some(draft.source().clone()),
        suspended: false,
        created_at: NOW,
        updated_at: NOW,
        deleted_at: None,
        revision: 1,
    };
    record.state = DraftState::Approved;
    record.card = Some(card.id);
    record.revision = 2;
    let approved = CardDraft::restore(record);

    assert_eq!(
        world.drafts.approve(&approved, 7, &card),
        Err(DraftRepositoryError::Conflict)
    );
    assert!(world.shelf(ml).cards.is_empty());
    ok(world.drafts.approve(&approved, 1, &card));

    assert_eq!(world.shelf(ml).cards, [card]);
    assert_eq!(ok(world.drafts.find(ml, draft.id())), Some(approved));
});

case!(rascunho_decidido_ou_de_outro_estudo_nao_muda, world, {
    let (ml, french) = (world.space("ML"), world.space("Francês"));
    let draft = world.draft(ml, "a?", None);
    ok(world.add(&draft));
    let mut gone = draft.clone();
    ok(gone.discard(NOW));
    ok(world.drafts.save(&gone, 1));
    let mut record = gone.record().clone();
    record.state = DraftState::Edited;
    record.revision = 3;

    assert!(world.drafts.save(&CardDraft::restore(record.clone()), 2).is_err());
    record.space = french;
    assert!(world.drafts.save(&CardDraft::restore(record), 2).is_err());
    assert_eq!(ok(world.drafts.find(french, draft.id())), None);
    assert_eq!(ok(world.drafts.find(ml, draft.id())), Some(gone));
});

case!(fila_entrega_na_ordem_e_uma_vez_so, world, {
    let ml = world.space("ML");
    let (first, second) = (world.excerpt(), world.excerpt());
    let (run, queued) = world.enqueue(ml, &[first.clone(), second.clone(), first.clone()]);
    assert_eq!(queued, 2);

    let one = world.start(ml, run);
    let two = world.start(ml, run);

    assert_eq!((&one.excerpt, &two.excerpt), (&first, &second));
    assert_eq!((one.attempt, one.space, one.run), (1, ml, run));
    assert_eq!(world.claim(ml, run, LEASE - Duration::from_millis(1)), None);
    assert_eq!(world.tasks(ml, run)[0].lease_until, Some(NOW + LEASE));
    assert_eq!(ok(world.queue.runs(ml)), [run]);
});

case!(rascunhos_da_tarefa_so_aparecem_quando_ela_termina, world, {
    let ml = world.space("ML");
    let excerpt = world.excerpt();
    let (run, _) = world.enqueue(ml, std::slice::from_ref(&excerpt));
    let claim = world.start(ml, run);
    let staged = world.draft(ml, "pela ferramenta?", Some(claim.ticket()));
    ok(world.add(&staged));
    assert!(world.visible(ml).is_empty());
    assert_eq!(ok(world.drafts.find(ml, staged.id())), None);
    assert_eq!(front(&world.shelf(ml).drafts), ["pela ferramenta?"]);
    assert!(!ok(world.queue.processed(ml, &excerpt)));
    let returned = world.draft(ml, "devolvido?", Some(claim.ticket()));

    ok(world.complete(&claim, &[returned]));

    assert_eq!(world.visible(ml), ["devolvido?", "pela ferramenta?"]);
    assert!(ok(world.queue.processed(ml, &excerpt)));
    assert_eq!(world.states(ml, run), [(JobState::Done, None)]);
    assert_eq!(world.complete(&claim, &[]), Err(QueueError::Lost));
    let late = world.draft(ml, "tarde?", Some(claim.ticket()));
    assert_eq!(world.add(&late), Err(DraftRepositoryError::StaleTicket));
});

case!(falha_apaga_o_que_a_tentativa_preparou, world, {
    let ml = world.space("ML");
    let excerpts = [world.excerpt(), world.excerpt(), world.excerpt()];
    let (run, _) = world.enqueue(ml, &excerpts);
    let releases = [
        Release::Retry,
        Release::Hold(Failure::TimedOut),
        Release::Drop(Failure::SourceGone),
    ];
    let claims: Vec<Claim> = (0..3).map(|_| world.start(ml, run)).collect();
    for (claim, release) in claims.iter().zip(releases) {
        ok(world.add(&world.draft(ml, "parcial?", Some(claim.ticket()))));
        ok(world.queue.release(claim, release, NOW));
    }

    assert!(world.shelf(ml).drafts.is_empty());
    assert_eq!(
        world.states(ml, run),
        [
            (JobState::Pending, None),
            (JobState::Pending, Some(Failure::TimedOut)),
            (JobState::Cancelled, Some(Failure::SourceGone)),
        ]
    );
    let again = world.start(ml, run);
    assert_eq!((again.item, again.attempt), (claims[0].item, 2));
    assert_eq!(world.claim(ml, run, Duration::ZERO), None);
});

case!(concessao_vencida_passa_a_outro_e_o_antigo_perde, world, {
    let ml = world.space("ML");
    let (run, _) = world.enqueue(ml, &[world.excerpt()]);
    let dead = world.start(ml, run);
    ok(world.add(&world.draft(ml, "da tentativa morta?", Some(dead.ticket()))));

    let Some(heir) = world.claim(ml, run, LEASE) else {
        panic!("contract: the expired lease was not taken over");
    };

    assert_eq!((heir.job, heir.attempt), (dead.job, 2));
    assert!(world.shelf(ml).drafts.is_empty());
    let late = world.draft(ml, "atrasado?", Some(dead.ticket()));
    assert_eq!(world.add(&late), Err(DraftRepositoryError::StaleTicket));
    assert_eq!(world.complete(&dead, &[late]), Err(QueueError::Lost));
    assert_eq!(world.queue.release(&dead, Release::Retry, NOW), Err(QueueError::Lost));
    ok(world.complete(&heir, &[world.draft(ml, "uma vez?", Some(heir.ticket()))]));
    assert_eq!(world.visible(ml), ["uma vez?"]);
});

case!(tarefa_abandonada_varias_vezes_espera_o_usuario, world, {
    let ml = world.space("ML");
    let (run, _) = world.enqueue(ml, &[world.excerpt()]);
    for round in 0..MAX_ATTEMPTS {
        assert!(world.claim(ml, run, LEASE * round).is_some(), "{round}");
    }

    assert_eq!(world.claim(ml, run, LEASE * MAX_ATTEMPTS), None);

    assert_eq!(world.states(ml, run), [(JobState::Pending, Some(Failure::Interrupted))]);
    ok(world.queue.resume(ml, run, NOW));
    assert!(world.claim(ml, run, Duration::ZERO).is_some());
    assert_eq!(ok(world.queue.recover(NOW)), 1);
    assert_eq!(world.states(ml, run), [(JobState::Pending, Some(Failure::Interrupted))]);
});

case!(cancelar_e_retomar, world, {
    let ml = world.space("ML");
    let excerpts = [world.excerpt(), world.excerpt(), world.excerpt()];
    let (run, _) = world.enqueue(ml, &excerpts);
    let done = world.start(ml, run);
    ok(world.complete(&done, &[world.draft(ml, "pronto?", Some(done.ticket()))]));
    let running = world.start(ml, run);
    ok(world.add(&world.draft(ml, "em andamento?", Some(running.ticket()))));

    ok(world.queue.hold(ml, run, Failure::Quota, NOW));
    assert_eq!(world.states(ml, run)[2], (JobState::Pending, Some(Failure::Quota)));
    ok(world.queue.cancel(ml, run, NOW));

    let cancelled = (JobState::Cancelled, None);
    assert_eq!(world.states(ml, run), [(JobState::Done, None), cancelled, cancelled]);
    assert_eq!(world.complete(&running, &[]), Err(QueueError::Lost));
    assert_eq!(front(&world.shelf(ml).drafts), ["pronto?"]);
    ok(world.queue.resume(ml, run, NOW));
    assert_eq!(world.claim(ml, run, Duration::ZERO), None);
});

case!(enfileirar_pula_o_que_esta_feito_ou_em_andamento, world, {
    let ml = world.space("ML");
    let excerpts = [world.excerpt(), world.excerpt(), world.excerpt()];
    let (run, _) = world.enqueue(ml, &excerpts);
    ok(world.complete(&world.start(ml, run), &[]));
    let running = world.start(ml, run);
    let changed = ExcerptRef {
        hash: Sha256::from_bytes([1; 32]),
        ..excerpts[0].clone()
    };
    let mut wanted = excerpts.to_vec();
    wanted.push(changed.clone());

    let (second, queued) = world.enqueue(ml, &wanted);

    assert_eq!(queued, 2);
    let requeued: Vec<ExcerptRef> = world.tasks(ml, second).into_iter().map(|task| task.excerpt).collect();
    assert_eq!(requeued, [excerpts[2].clone(), changed]);
    assert_eq!(world.states(ml, run)[2], (JobState::Cancelled, None));
    ok(world.complete(&running, &[]));
    let (third, queued) = world.enqueue(ml, &excerpts[..2]);
    assert_eq!(queued, 0);
    assert_eq!(world.queue.run(ml, third).map(|_| ()), Err(QueueError::NotFound));
    assert_eq!(ok(world.queue.runs(ml)), [run, second]);
});

case!(estudos_nao_se_misturam, world, {
    let (ml, french) = (world.space("ML"), world.space("Francês"));
    let excerpt = world.excerpt();
    let (run, _) = world.enqueue(ml, std::slice::from_ref(&excerpt));

    assert_eq!(world.claim(french, run, Duration::ZERO), None);
    assert_eq!(world.queue.run(french, run).map(|_| ()), Err(QueueError::NotFound));
    assert_eq!(world.queue.cancel(french, run, NOW), Err(QueueError::NotFound));
    assert_eq!(world.queue.resume(french, run, NOW), Err(QueueError::NotFound));
    assert_eq!(
        world.queue.hold(french, run, Failure::Quota, NOW),
        Err(QueueError::NotFound)
    );
    let claim = world.start(ml, run);
    let smuggled = world.draft(french, "de fora?", Some(claim.ticket()));
    assert!(world.add(&smuggled).is_err());
    assert!(world.complete(&claim, &[smuggled]).is_err());
    let forged = Claim {
        space: french,
        ..claim.clone()
    };
    assert_eq!(world.complete(&forged, &[]), Err(QueueError::Lost));
    ok(world.complete(&claim, &[]));
    assert!(!ok(world.queue.processed(french, &excerpt)));
    assert_eq!(world.enqueue(french, &[excerpt]).1, 1);
    assert!(world.shelf(french).drafts.is_empty());
});

case!(parar_uma_execucao_nao_toca_em_outra_em_andamento, world, {
    let (ml, french) = (world.space("ML"), world.space("Francês"));
    let (run, _) = world.enqueue(ml, &[world.excerpt()]);
    let claim = world.start(ml, run);
    ok(world.add(&world.draft(ml, "em andamento?", Some(claim.ticket()))));
    let (other, _) = world.enqueue(french, &[world.excerpt()]);
    ok(world.queue.hold(french, other, Failure::Quota, NOW));
    ok(world.queue.cancel(french, other, NOW));
    let (third, _) = world.enqueue(french, &[world.excerpt()]);
    ok(world.queue.release(&world.start(french, third), Release::Retry, NOW));
    world.enqueue(french, &[world.excerpt()]);

    assert_eq!(front(&world.shelf(ml).drafts), ["em andamento?"]);
    ok(world.complete(&claim, &[]));
    assert_eq!(world.visible(ml), ["em andamento?"]);
});
