#![cfg(test)]

mod common;

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration as Took, Instant};

use cards::{
    CardContent, CardDraft, CardError, CardRepository, DraftState, Drafting, DraftingPorts, Field, Generation,
    MAX_ANSWER_CHARS, MAX_PER_EXCERPT, MAX_QUESTION_CHARS, Meaning, Outcome, Proposal, ProposalPorts, Proposals,
    Reason, Rejection, SIMILAR, Scope, Submission, Target, check_draft, normalize,
};
use common::{World, ok};
use kernel::{ClassId, IdGenerator, NoteId, RepoId, Sha256, SourceRef, SpaceId};
use testkit::{InMemoryDrafts, InMemoryOrigins};

// The vector of a question is its angle, in degrees, written after the last colon.
#[derive(Default)]
struct Angles {
    prepared: Mutex<HashSet<String>>,
}

impl Meaning for Angles {
    fn prepare(&self, texts: &[String]) {
        self.prepared.lock().expect("prepared").extend(texts.iter().cloned());
    }

    fn vector(&self, text: &str) -> Option<Vec<f32>> {
        let ready = self.prepared.lock().expect("prepared").contains(text);
        let degrees: f32 = text.rsplit(':').next()?.trim().parse().ok()?;
        ready.then(|| vec![degrees.to_radians().cos(), degrees.to_radians().sin()])
    }
}

struct Desk {
    angles: Option<Angles>,
    world: World,
    drafts: InMemoryDrafts,
    origins: InMemoryOrigins,
}

impl Desk {
    fn new() -> Self {
        let world = World::new();
        let drafts = InMemoryDrafts::new(world.repository.clone());
        Self {
            angles: None,
            world,
            drafts,
            origins: InMemoryOrigins::default(),
        }
    }

    fn study(&self, name: &str) -> (SpaceId, SourceRef) {
        let space = self.world.spaces.study(name);
        (space, self.note(space))
    }

    fn note(&self, space: SpaceId) -> SourceRef {
        let source = SourceRef::note(NoteId::from(self.world.ids.next_id()));
        self.origins.add(space, source.clone());
        source
    }

    fn proposals(&self) -> Proposals<'_> {
        Proposals::new(ProposalPorts {
            inbox: &self.drafts,
            studies: &self.world.spaces,
            origins: &self.origins,
            clock: &self.world.clock,
            ids: &self.world.ids,
            meaning: self.angles.as_ref().map(|angles| angles as &dyn Meaning),
        })
    }

    fn drafting(&self) -> Drafting<'_> {
        Drafting::new(DraftingPorts {
            drafts: &self.drafts,
            studies: &self.world.spaces,
            clock: &self.world.clock,
            ids: &self.world.ids,
            meaning: self.angles.as_ref().map(|angles| angles as &dyn Meaning),
        })
    }

    fn submit(&self, space: SpaceId, proposals: Vec<Proposal>) -> Submission {
        ok(self.proposals().submit(space, Generation::Tool, proposals))
    }

    fn one(&self, space: SpaceId, source: &SourceRef, front: &str) -> CardDraft {
        let mut submission = self.submit(space, vec![basic(source, front)]);
        assert_eq!(submission.rejected, []);
        submission.accepted.remove(0).draft
    }

    fn pending(&self, space: SpaceId) -> Vec<CardDraft> {
        ok(self.drafting().list(space))
    }
}

fn content(front: &str, back: &str) -> CardContent {
    CardContent::Basic {
        front: front.to_owned(),
        back: back.to_owned(),
    }
}

fn cloze(text: &str) -> CardContent {
    CardContent::Cloze { text: text.to_owned() }
}

fn basic(source: &SourceRef, front: &str) -> Proposal {
    Proposal {
        content: content(front, "porque sim"),
        source: Some(source.clone()),
    }
}

fn reasons(submission: &Submission) -> Vec<(usize, Reason, Field)> {
    submission
        .rejected
        .iter()
        .map(|one| (one.index, one.rejection.reason, one.rejection.field))
        .collect()
}

#[test]
fn card_sem_origem() {
    let desk = Desk::new();
    let (ml, _) = desk.study("ML");
    let proposal = Proposal {
        content: content("Por que normalizar?", "Para convergir"),
        source: None,
    };

    let submission = desk.submit(ml, vec![proposal]);

    assert!(submission.accepted.is_empty());
    assert_eq!(reasons(&submission), [(0, Reason::MissingSource, Field::Source)]);
    let message = submission.rejected[0].rejection.to_string();
    for word in ["origem", "nota", "trecho", "aula"] {
        assert!(message.contains(word), "{message}");
    }
    assert!(desk.pending(ml).is_empty());
}

#[test]
fn lote_com_erro_parcial() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let mut batch: Vec<Proposal> = (0..8).map(|n| basic(&note, &format!("Pergunta número {n}?"))).collect();
    batch.insert(2, basic(&note, "   "));
    batch.insert(
        7,
        Proposal {
            content: cloze("sem lacuna alguma"),
            source: Some(note.clone()),
        },
    );

    let submission = desk.submit(ml, batch);

    assert_eq!(submission.accepted.len(), 8);
    assert_eq!(
        reasons(&submission),
        [(2, Reason::Empty, Field::Front), (7, Reason::NoCloze, Field::Text)]
    );
    let pending = desk.pending(ml);
    assert_eq!(pending.len(), 8);
    assert!(pending.iter().all(|draft| draft.state() == DraftState::Proposed));
    assert!(ok(desk.world.cards().list(ml)).is_empty());
}

#[test]
fn excesso_de_cards() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let mut batch: Vec<Proposal> = (0..15)
        .map(|n| basic(&note, &format!("Pergunta número {n}?")))
        .collect();
    batch[1] = basic(&note, "");

    let submission = desk.submit(ml, batch);

    let accepted: Vec<usize> = submission.accepted.iter().map(|one| one.index).collect();
    assert_eq!(accepted, [0, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    let mut expected = vec![(1, Reason::Empty, Field::Front)];
    expected.extend((11..15).map(|n| (n, Reason::TooManyForExcerpt, Field::Card)));
    assert_eq!(reasons(&submission), expected);
    assert_eq!(submission.rejected[1].rejection.reason.limit(), Some(MAX_PER_EXCERPT));
    assert_eq!(desk.pending(ml).len(), 10);
}

#[test]
fn o_limite_vale_por_trecho_e_por_geracao() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let other = desk.note(ml);
    let ticket = desk.drafts.start_task(ml, note.clone(), Sha256::from_bytes([7; 32]));
    let excerpt = |ticket, source: &SourceRef| Generation::Excerpt {
        ticket,
        source: source.clone(),
        hash: Sha256::from_bytes([7; 32]),
    };
    let numbered = |from: u32, to: u32, source: &SourceRef| -> Vec<Proposal> {
        (from..to)
            .map(|n| basic(source, &format!("Questão {n} de álgebra")))
            .collect()
    };

    let first = ok(desk
        .proposals()
        .submit(ml, excerpt(ticket, &note), numbered(0, 7, &note)));
    let second = ok(desk
        .proposals()
        .submit(ml, excerpt(ticket, &note), numbered(20, 27, &note)));
    let mut two_sources = numbered(40, 50, &other);
    two_sources.extend(numbered(60, 70, &note));
    let tool = desk.submit(ml, two_sources);

    assert_eq!((first.accepted.len(), second.accepted.len()), (7, 3));
    assert_eq!(tool.accepted.len(), 20);
}

#[test]
fn lote_grande_demais_e_cortado() {
    let desk = Desk::new();
    let (ml, _) = desk.study("ML");
    let batch: Vec<Proposal> = (0..103)
        .map(|n| basic(&desk.note(ml), &format!("Item {n}: o que é?")))
        .collect();

    let submission = desk.submit(ml, batch);

    assert_eq!(submission.accepted.len(), 100);
    assert_eq!(submission.rejected.len(), 3);
    assert_eq!(submission.rejected[0].rejection.reason, Reason::TooManyInBatch);
}

#[test]
fn tabela_de_validacoes_do_conteudo() {
    let q = "p".repeat(MAX_QUESTION_CHARS);
    let a = "r".repeat(MAX_ANSWER_CHARS);
    let long_q = format!("{q}p");
    let long_a = format!("{a}r");
    let accented = "é".repeat(MAX_QUESTION_CHARS);
    let reversible = |front: &str, back: &str| CardContent::Reversible {
        front: front.to_owned(),
        back: back.to_owned(),
    };
    let refused = |reason, field| Err(Rejection { reason, field });
    let cases = [
        (content(&q, &a), Ok(())),
        (content(&format!("  {accented}  "), "r"), Ok(())),
        (content("", "r"), refused(Reason::Empty, Field::Front)),
        (content(" \n\t", "r"), refused(Reason::Empty, Field::Front)),
        (content("\u{200b}\u{feff}", "r"), refused(Reason::Empty, Field::Front)),
        (content("p", " "), refused(Reason::Empty, Field::Back)),
        (content(&long_q, "r"), refused(Reason::QuestionTooLong, Field::Front)),
        (content("p", &long_a), refused(Reason::AnswerTooLong, Field::Back)),
        (reversible("p", &long_q), refused(Reason::QuestionTooLong, Field::Back)),
        (reversible("p", &q), Ok(())),
        (cloze("A {{c1::capital}} é Paris"), Ok(())),
        (cloze("nada escondido"), refused(Reason::NoCloze, Field::Text)),
        (cloze("{{c1::sem fim"), refused(Reason::InvalidCloze, Field::Text)),
        (cloze("{{c0::x}}"), refused(Reason::InvalidCloze, Field::Text)),
        (
            cloze(&format!("{long_q} {{{{c1::x}}}}")),
            refused(Reason::QuestionTooLong, Field::Text),
        ),
        (
            cloze(&format!("{{{{c1::{long_a}}}}}")),
            refused(Reason::AnswerTooLong, Field::Text),
        ),
        (
            cloze(&"{{c1::x}} ".repeat(200)),
            refused(Reason::TextTooLong, Field::Text),
        ),
    ];

    for (row, (card, expected)) in cases.into_iter().enumerate() {
        assert_eq!(check_draft(&card), expected, "linha {row}");
    }
}

#[test]
fn normalizacao_de_perguntas() {
    let cases = [
        ("  O QUE   é\n Regressão?  ", "o que e regressao?"),
        ("c\u{327}a\u{303}o", "cao"),
        ("Straße", "strasse"),
        ("Œuvre ÆON", "oeuvre aeon"),
        ("zero\u{200b}largura", "zerolargura"),
        ("й и\u{306}", "й и\u{306}"),
        ("Ça fête Noël à İstanbul", "ca fete noel a istanbul"),
    ];
    for (text, expected) in cases {
        assert_eq!(normalize(text), expected, "{text:?}");
    }
}

#[test]
fn pergunta_identica() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    ok(desk
        .world
        .cards()
        .create(ml, content("O que é  regularização?", "penalidade"), None));
    desk.one(ml, &note, "Por que usar validação cruzada?");

    let submission = desk.submit(
        ml,
        vec![
            basic(&note, "o que e REGULARIZACAO?"),
            basic(&note, "  o que é\tregularizac\u{327}a\u{303}o?  "),
            basic(&note, "POR QUE USAR VALIDACAO   CRUZADA?"),
            basic(&note, "Pergunta nova?"),
            basic(&note, "pergunta NOVA?"),
        ],
    );

    assert_eq!(submission.accepted.len(), 1);
    assert_eq!(
        reasons(&submission),
        [0, 1, 2, 4].map(|at| (at, Reason::Duplicate, Field::Card))
    );
}

#[test]
fn o_verso_reversivel_e_a_lacuna_tambem_sao_perguntas() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let reversible = CardContent::Reversible {
        front: "cão".to_owned(),
        back: "dog".to_owned(),
    };
    ok(desk.world.cards().create(ml, reversible, None));
    ok(desk
        .world
        .cards()
        .create(ml, cloze("Paris é a capital da {{c1::França::país}}"), None));
    let proposal = |content| Proposal {
        content,
        source: Some(note.clone()),
    };

    let submission = desk.submit(
        ml,
        vec![
            proposal(content("Dog", "cachorro")),
            proposal(cloze("Paris é a capital da {{c1::Itália}}")),
            proposal(cloze("{{c1::Paris}} é a capital da França")),
        ],
    );

    assert_eq!(submission.accepted.len(), 1);
    assert_eq!(submission.accepted[0].index, 2);
}

#[test]
fn duplicata_em_outro_estudo() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let (french, _) = desk.study("Francês");
    desk.world.spaces.link(ml, french);
    ok(desk
        .world
        .cards()
        .create(french, content("O que é overfitting?", "sobreajuste"), None));
    let source = desk.note(french);
    desk.one(french, &source, "O que é underfitting?");
    let alone = Desk::new();
    let (alone_ml, alone_note) = alone.study("ML");

    for front in ["O que é overfitting?", "O que é underfitting?"] {
        let shared = desk.submit(ml, vec![basic(&note, front)]);
        let lonely = alone.submit(alone_ml, vec![basic(&alone_note, front)]);

        assert_eq!((shared.accepted.len(), lonely.accepted.len()), (1, 1), "{front}");
        assert!(shared.rejected.is_empty());
        assert!(shared.accepted[0].similar.iter().all(|one| match one.target {
            Target::Draft(id) => desk.pending(ml).iter().any(|draft| draft.id() == id),
            Target::Card(_) => false,
        }));
    }
}

#[test]
fn parecidos_sao_sinalizados_e_aceitos() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let card = ok(desk
        .world
        .cards()
        .create(ml, content("Por que o gradiente descendente converge?", "r"), None));
    ok(desk.world.cards().create(ml, content("What is recall?", "r"), None));

    let submission = desk.submit(
        ml,
        vec![
            basic(&note, "Por que o gradiente descendente diverge?"),
            basic(&note, "What is precision?"),
            basic(&note, "Como funciona uma árvore de decisão?"),
        ],
    );

    assert_eq!(submission.accepted.len(), 3);
    let near = &submission.accepted[0].similar;
    assert_eq!(near.len(), 1);
    assert_eq!(near[0].target, Target::Card(card.id));
    assert!(near[0].score >= SIMILAR && near[0].score < 1.0);
    assert!(submission.accepted[1].similar.is_empty());
    assert!(submission.accepted[2].similar.is_empty());
}

#[test]
fn textos_curtos_e_so_simbolos_nao_se_parecem_por_acaso() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    desk.one(ml, &note, "∑");

    let submission = desk.submit(ml, vec![basic(&note, "∫"), basic(&note, "?"), basic(&note, "π")]);

    assert_eq!(submission.accepted.len(), 3);
    assert!(submission.accepted.iter().all(|one| one.similar.is_empty()));
}

#[test]
fn milhares_de_cards_nao_tornam_a_proposta_lenta() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    for n in 0..5000 {
        let front = format!("Pergunta {n} sobre o assunto {} e o efeito {}", n * 7, n % 13);
        ok(desk.world.cards().create(ml, content(&front, "r"), None));
    }
    let batch: Vec<Proposal> = (0..10)
        .map(|n| basic(&note, &format!("Por que o método {n} falha com dados esparsos?")))
        .collect();

    let started = Instant::now();
    let submission = desk.submit(ml, batch);

    assert_eq!(submission.accepted.len(), 10);
    assert!(started.elapsed() < Took::from_secs(10), "{:?}", started.elapsed());
}

#[test]
fn a_origem_precisa_ser_do_estudo() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let (french, french_note) = desk.study("Francês");
    desk.world.spaces.link(ml, french);
    let repository = SourceRef::repository(RepoId::from(desk.world.ids.next_id()), None).expect("repo");
    let class = SourceRef::class(ClassId::from(desk.world.ids.next_id()));
    desk.origins.add(ml, repository.clone());

    let submission = desk.submit(
        ml,
        vec![
            basic(&french_note, "De outro estudo?"),
            basic(&repository, "De um repositório?"),
            basic(&class, "De uma aula desconhecida?"),
            basic(&note, "Da própria nota?"),
        ],
    );

    assert_eq!(
        reasons(&submission),
        [
            (0, Reason::UnknownSource, Field::Source),
            (1, Reason::UnsupportedSource, Field::Source),
            (2, Reason::UnknownSource, Field::Source),
        ]
    );
    assert_eq!(submission.accepted[0].draft.source(), &note);
    assert_eq!(submission.accepted[0].draft.space(), ml);
}

#[test]
fn so_estudo_ativo_recebe_propostas() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let project = desk.world.spaces.project("brain");
    desk.world.spaces.archive(ml);

    for (space, expected) in [(ml, CardError::SpaceArchived), (project, CardError::NotAStudy)] {
        let refused = desk
            .proposals()
            .submit(space, Generation::Tool, vec![basic(&note, "x?")]);
        assert_eq!(refused.map(|_| ()), Err(expected));
    }
}

#[test]
fn rascunho_nao_aparece_na_revisao_ate_ser_aprovado() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let draft = desk.one(ml, &note, "Por que usar dropout?");
    assert!(desk.world.queued(ml).is_empty());
    assert!(ok(desk.world.cards().queue(Scope::AllStudies)).items.is_empty());
    let edited = ok(desk.drafting().edit(
        ml,
        draft.id(),
        draft.revision(),
        content("Por que o dropout ajuda?", "coadaptação"),
    ));
    assert_eq!(edited.state(), DraftState::Edited);
    assert!(desk.world.queued(ml).is_empty());

    let card = ok(desk.drafting().approve(ml, edited.id(), edited.revision()));

    assert_eq!(card.content, content("Por que o dropout ajuda?", "coadaptação"));
    assert_eq!(card.source, Some(note));
    assert_eq!(card.space, ml);
    assert_eq!(desk.world.queued(ml).len(), 1);
    let stored = &desk.pending(ml)[0];
    assert_eq!(
        (stored.state(), stored.record().card),
        (DraftState::Approved, Some(card.id))
    );
    assert_eq!(stored.record().proposed, *draft.content());
}

#[test]
fn rascunho_decidido_nao_muda_mais() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let approved = desk.one(ml, &note, "Primeira pergunta?");
    let discarded = desk.one(ml, &note, "Outra, bem diferente?");
    ok(desk.drafting().approve(ml, approved.id(), 1));
    ok(desk.drafting().discard(ml, discarded.id(), 1));

    for id in [approved.id(), discarded.id()] {
        let drafting = desk.drafting();
        assert_eq!(
            drafting.edit(ml, id, 2, content("x?", "y")).map(|_| ()),
            Err(CardError::DraftDecided)
        );
        assert_eq!(drafting.approve(ml, id, 2).map(|_| ()), Err(CardError::DraftDecided));
        assert_eq!(drafting.discard(ml, id, 2), Err(CardError::DraftDecided));
    }
    assert_eq!(ok(desk.world.cards().list(ml)).len(), 1);
}

#[test]
fn edicao_e_aprovacao_obedecem_as_mesmas_regras() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let draft = desk.one(ml, &note, "Pergunta proposta?");
    ok(desk.world.cards().create(ml, content("Já existe?", "r"), None));
    let drafting = desk.drafting();

    let long = content(&"p".repeat(301), "r");
    let refused = drafting.edit(ml, draft.id(), 1, long).map(|_| ());
    assert!(matches!(refused, Err(CardError::Rejected(found)) if found.reason == Reason::QuestionTooLong));
    let edited = ok(drafting.edit(ml, draft.id(), 1, content("já EXISTE?", "r")));
    let refused = drafting.approve(ml, draft.id(), edited.revision()).map(|_| ());

    assert!(matches!(refused, Err(CardError::Rejected(found)) if found.reason == Reason::Duplicate));
    assert_eq!(ok(desk.world.cards().list(ml)).len(), 1);
    assert_eq!(desk.pending(ml)[0].state(), DraftState::Edited);
}

#[test]
fn revisao_antiga_e_outro_estudo_nao_alcancam_o_rascunho() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let (french, _) = desk.study("Francês");
    let draft = desk.one(ml, &note, "Só de ML?");
    let drafting = desk.drafting();
    ok(drafting.edit(ml, draft.id(), 1, content("Só de ML mesmo?", "r")));

    assert_eq!(
        drafting.approve(ml, draft.id(), 1).map(|_| ()),
        Err(CardError::Conflict)
    );
    assert_eq!(
        drafting.approve(french, draft.id(), 2).map(|_| ()),
        Err(CardError::DraftNotFound)
    );
    assert_eq!(drafting.discard(french, draft.id(), 2), Err(CardError::DraftNotFound));
    assert!(ok(drafting.list(french)).is_empty());
    assert!(desk.world.repository.cards(ml).expect("cards").is_empty());
}

#[test]
fn descartado_de_um_trecho_so_volta_se_o_trecho_mudar() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let generation = |hash: u8| {
        let hash = Sha256::from_bytes([hash; 32]);
        Generation::Excerpt {
            ticket: desk.drafts.start_task(ml, note.clone(), hash),
            source: note.clone(),
            hash,
        }
    };
    let proposal = Proposal {
        content: content("Por que embaralhar os dados?", "r"),
        source: None,
    };
    let asked = generation(1);
    let Generation::Excerpt { ticket, .. } = asked.clone() else {
        unreachable!()
    };
    let first = ok(desk.proposals().submit(ml, asked, vec![proposal.clone()]));
    assert!(desk.pending(ml).is_empty(), "rascunho de tarefa em andamento");
    desk.drafts.finish_task(ml, ticket);
    ok(desk.drafting().discard(ml, first.accepted[0].draft.id(), 1));

    let other = Sha256::from_bytes([1; 32]);
    let again = Generation::Excerpt {
        ticket: desk.drafts.start_task(ml, desk.note(ml), other),
        source: note.clone(),
        hash: other,
    };
    let same = ok(desk.proposals().submit(ml, again, vec![proposal.clone()]));
    let changed = ok(desk.proposals().submit(ml, generation(2), vec![proposal]));

    assert_eq!(reasons(&same), [(0, Reason::Discarded, Field::Card)]);
    assert_eq!(changed.accepted.len(), 1);
}

#[test]
fn geracao_de_trecho_nao_aceita_outra_origem() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let other = desk.note(ml);
    let generation = Generation::Excerpt {
        ticket: desk.drafts.start_task(ml, note.clone(), Sha256::from_bytes([1; 32])),
        source: note.clone(),
        hash: Sha256::from_bytes([1; 32]),
    };

    let submission = ok(desk.proposals().submit(
        ml,
        generation,
        vec![basic(&other, "Fora do trecho?"), basic(&note, "Dentro?")],
    ));

    assert_eq!(reasons(&submission), [(0, Reason::ForeignSource, Field::Source)]);
    assert_eq!(submission.accepted.len(), 1);
}

#[test]
fn orientacoes_trazem_regras_e_exemplos_so_do_estudo() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let (french, french_note) = desk.study("Francês");
    let kept = desk.one(ml, &note, "Mantida como veio?");
    let changed = desk.one(ml, &note, "Vai ser corrigida pelo usuário?");
    let dropped = desk.one(ml, &note, "Totalmente dispensável, certo?");
    desk.one(ml, &note, "Ainda esperando decisão?");
    let foreign = desk.one(french, &french_note, "Comment dit-on chien?");
    ok(desk.drafting().approve(ml, kept.id(), 1));
    ok(desk.drafting().edit(ml, changed.id(), 1, content("Corrigida?", "sim")));
    ok(desk.drafting().approve(ml, changed.id(), 2));
    ok(desk.drafting().discard(ml, dropped.id(), 1));
    ok(desk.drafting().discard(french, foreign.id(), 1));

    let guidelines = ok(desk.proposals().guidelines(ml));

    let rules = guidelines.rules.join(" ");
    for word in ["Uma ideia por card", "por quê", "o que acontece se", "sim ou não"] {
        assert!(rules.contains(word), "{word}");
    }
    let mut outcomes: Vec<(Outcome, CardContent)> = guidelines
        .examples
        .iter()
        .map(|example| (example.outcome, example.content.clone()))
        .collect();
    outcomes.sort_by_key(|(outcome, _)| *outcome as u8);
    assert_eq!(
        outcomes,
        [
            (Outcome::Approved, kept.content().clone()),
            (Outcome::Edited, content("Corrigida?", "sim")),
            (Outcome::Discarded, dropped.content().clone()),
        ]
    );
}

#[test]
fn erros_e_debug_nao_mostram_conteudo() {
    let desk = Desk::new();
    let (ml, note) = desk.study("ML");
    let submission = desk.submit(ml, vec![basic(&note, "SEGREDO?"), basic(&note, "SEGREDO?")]);
    let guidelines = {
        ok(desk.drafting().discard(ml, submission.accepted[0].draft.id(), 1));
        ok(desk.proposals().guidelines(ml))
    };

    let shown = format!(
        "{submission:?} {guidelines:?} {:?} {}",
        basic(&note, "SEGREDO?"),
        submission.rejected[0].rejection
    );

    assert!(!shown.contains("SEGREDO"), "{shown}");
}

#[test]
fn a_question_close_in_meaning_is_flagged_though_no_word_of_it_repeats() {
    let mut desk = Desk::new();
    desk.angles = Some(Angles::default());
    let (ml, note) = desk.study("ML");
    let first = desk.one(ml, &note, "Capital francesa? :0");

    // cos 33° = 0,839 and cos 35° = 0,819, around the threshold of 0,83.
    let close = desk.submit(ml, vec![basic(&note, "Sede do governo gaulês? :33")]);
    assert_eq!(close.rejected, []);
    let flagged: Vec<Target> = close.accepted[0].similar.iter().map(|similar| similar.target).collect();
    assert_eq!(flagged, [Target::Draft(first.id())]);
    let second = close.accepted[0].draft.id();

    let far = desk.submit(ml, vec![basic(&note, "Onde fica o Louvre hoje? :-35")]);
    assert_eq!(far.accepted[0].similar, []);

    let found = ok(desk
        .proposals()
        .similar_contents(ml, &content("Qual cidade manda lá? :10", "x")));
    let found: Vec<Target> = found.iter().map(|(similar, _)| similar.target).collect();
    assert_eq!(found, [Target::Draft(first.id()), Target::Draft(second)]);

    // Looking up never computes: what was not prepared is compared by words only.
    let restarted = Angles::default();
    desk.angles = Some(restarted);
    assert_eq!(ok(desk.drafting().similar_to(ml, second)), []);
    ok(desk.drafting().prepare_similar(ml));
    let flagged = ok(desk.drafting().similar_to(ml, second));
    let flagged: Vec<Target> = flagged.iter().map(|similar| similar.target).collect();
    assert_eq!(flagged, [Target::Draft(first.id())]);
}
