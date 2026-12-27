use std::collections::{HashMap, HashSet};
use std::fmt;

use kernel::{CardId, DraftId, IdGenerator, Sha256, SourceRef, SpaceId};
use time::OffsetDateTime;

use crate::ports::Meaning;
use crate::similarity::{SIMILAR_MEANING, Trigrams, normalize};
use crate::{CardContent, CardDraft, CardError, DraftRecord, DraftState, Shelf, Ticket};

pub const MAX_QUESTION_CHARS: usize = 300;
pub const MAX_ANSWER_CHARS: usize = 600;
pub const MAX_CLOZE_SOURCE_CHARS: usize = 1200;
pub const MAX_PER_EXCERPT: usize = 10;
pub const MAX_BATCH: usize = 100;
pub const EXAMPLES_PER_OUTCOME: usize = 5;
const SIMILAR_SHOWN: usize = 3;

pub const WRITING_RULES: [&str; 6] = [
    "Uma ideia por card.",
    "Prefira perguntas de \"por quê\" e \"o que acontece se\".",
    "Não faça perguntas de sim ou não.",
    "A pergunta precisa ser entendida sozinha, sem o texto de origem.",
    "A resposta é curta e direta.",
    "Não repita uma pergunta que o estudo já tem.",
];

#[derive(Clone, PartialEq, Eq)]
pub struct Proposal {
    pub content: CardContent,
    pub source: Option<SourceRef>,
}

impl fmt::Debug for Proposal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Proposal({:?})", self.content)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Generation {
    Tool,
    Excerpt {
        ticket: Ticket,
        source: SourceRef,
        hash: Sha256,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Source,
    Front,
    Back,
    Text,
    Card,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Reason {
    #[error("indique a nota, o trecho do livro ou a aula de origem")]
    MissingSource,
    #[error("a origem não existe neste estudo")]
    UnknownSource,
    #[error("a origem precisa ser uma nota, um trecho de livro ou uma aula")]
    UnsupportedSource,
    #[error("a origem precisa ser o trecho desta tarefa")]
    ForeignSource,
    #[error("não pode ficar vazio")]
    Empty,
    #[error("a pergunta passa de {MAX_QUESTION_CHARS} caracteres")]
    QuestionTooLong,
    #[error("a resposta passa de {MAX_ANSWER_CHARS} caracteres")]
    AnswerTooLong,
    #[error("o texto da lacuna passa de {MAX_CLOZE_SOURCE_CHARS} caracteres")]
    TextTooLong,
    #[error("um card de lacuna precisa de ao menos uma lacuna, escrita como {{{{c1::resposta}}}}")]
    NoCloze,
    #[error("há uma lacuna mal formada: use {{{{c1::resposta}}}}, sem aninhar")]
    InvalidCloze,
    #[error("o estudo já tem essa pergunta")]
    Duplicate,
    #[error("essa pergunta já foi descartada para este trecho sem mudanças")]
    Discarded,
    #[error("o limite é de {MAX_PER_EXCERPT} cards por trecho em cada geração")]
    TooManyForExcerpt,
    #[error("o limite é de {MAX_BATCH} propostas por lote")]
    TooManyInBatch,
}

impl Reason {
    pub fn limit(self) -> Option<usize> {
        match self {
            Self::QuestionTooLong => Some(MAX_QUESTION_CHARS),
            Self::AnswerTooLong => Some(MAX_ANSWER_CHARS),
            Self::TextTooLong => Some(MAX_CLOZE_SOURCE_CHARS),
            Self::TooManyForExcerpt => Some(MAX_PER_EXCERPT),
            Self::TooManyInBatch => Some(MAX_BATCH),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rejection {
    pub reason: Reason,
    pub field: Field,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let field = match self.field {
            Field::Source => "origem",
            Field::Front => "frente",
            Field::Back => "verso",
            Field::Text => "texto",
            Field::Card => "card",
        };
        write!(f, "{field}: {}", self.reason)
    }
}

const fn refused(reason: Reason, field: Field) -> Rejection {
    Rejection { reason, field }
}

fn length(text: &str) -> usize {
    text.trim().chars().count()
}

pub fn check_draft(content: &CardContent) -> Result<(), Rejection> {
    if let CardContent::Cloze { text } = content
        && length(text) > MAX_CLOZE_SOURCE_CHARS
    {
        return Err(refused(Reason::TextTooLong, Field::Text));
    }
    let (front, back) = match content {
        CardContent::Cloze { .. } => (Field::Text, Field::Text),
        _ => (Field::Front, Field::Back),
    };
    content.validate().map_err(|error| match error {
        CardError::EmptyFront => refused(Reason::Empty, Field::Front),
        CardError::EmptyBack => refused(Reason::Empty, Field::Back),
        CardError::NoCloze => refused(Reason::NoCloze, Field::Text),
        _ => refused(Reason::InvalidCloze, Field::Text),
    })?;
    for face in content.faces() {
        let Some(prompt) = content.prompt(face) else {
            continue;
        };
        let (question, answer) = match face {
            crate::Face::Reverse => (back, front),
            _ => (front, back),
        };
        if normalize(&prompt.question).is_empty() {
            return Err(refused(Reason::Empty, question));
        }
        if normalize(&prompt.answer).is_empty() {
            return Err(refused(Reason::Empty, answer));
        }
        if length(&prompt.question) > MAX_QUESTION_CHARS {
            return Err(refused(Reason::QuestionTooLong, question));
        }
        if length(&prompt.answer) > MAX_ANSWER_CHARS {
            return Err(refused(Reason::AnswerTooLong, answer));
        }
    }
    Ok(())
}

pub(crate) fn keys(content: &CardContent) -> Vec<String> {
    content.asked().iter().map(|question| normalize(question)).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Card(CardId),
    Draft(DraftId),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Similar {
    pub target: Target,
    pub score: f32,
}

#[derive(Debug, Default)]
pub(crate) struct Index {
    questions: HashSet<String>,
    trigrams: Vec<(Target, Trigrams)>,
    meanings: Vec<(Target, Vec<f32>)>,
}

impl Index {
    pub(crate) fn of(shelf: &Shelf, meaning: Option<&dyn Meaning>) -> Self {
        let mut index = Self::default();
        for (target, content) in held(shelf) {
            index.add(target, content, meaning);
        }
        index
    }

    pub(crate) fn add(&mut self, target: Target, content: &CardContent, meaning: Option<&dyn Meaning>) {
        let vectors = vectors(content, meaning);
        self.meanings.extend(vectors.into_iter().map(|vector| (target, vector)));
        for key in keys(content) {
            self.trigrams.push((target, Trigrams::of(&key)));
            self.questions.insert(key);
        }
    }

    pub(crate) fn holds(&self, content: &CardContent) -> bool {
        keys(content).iter().any(|key| self.questions.contains(key))
    }

    pub(crate) fn similar(
        &self,
        content: &CardContent,
        meaning: Option<&dyn Meaning>,
        except: Option<Target>,
    ) -> Vec<Similar> {
        let mut best: Vec<Similar> = Vec::new();
        let mut keep = |target: Target, score: f32| match best.iter_mut().find(|found| found.target == target) {
            Some(found) => found.score = found.score.max(score),
            None => best.push(Similar { target, score }),
        };
        for mine in vectors(content, meaning) {
            for (target, theirs) in self.meanings.iter().filter(|(target, _)| Some(*target) != except) {
                let score = cosine(&mine, theirs);
                if score >= SIMILAR_MEANING {
                    keep(*target, score);
                }
            }
        }
        for key in keys(content) {
            let mine = Trigrams::of(&key);
            for (target, theirs) in &self.trigrams {
                if Some(*target) == except {
                    continue;
                }
                let Some(score) = mine.resembles(theirs) else {
                    continue;
                };
                keep(*target, score);
            }
        }
        best.sort_by(|one, other| other.score.total_cmp(&one.score));
        best.truncate(SIMILAR_SHOWN);
        best
    }
}

// What a new question is compared with: the cards of the study and the drafts still waiting.
fn held(shelf: &Shelf) -> impl Iterator<Item = (Target, &CardContent)> {
    let cards = shelf.cards.iter().map(|card| (Target::Card(card.id), &card.content));
    let pending = shelf.drafts.iter().filter(|draft| draft.state().is_pending());
    cards.chain(pending.map(|draft| (Target::Draft(draft.id()), draft.content())))
}

fn asked(content: &CardContent) -> Vec<String> {
    content.asked().iter().map(|question| question.to_string()).collect()
}

fn vectors(content: &CardContent, meaning: Option<&dyn Meaning>) -> Vec<Vec<f32>> {
    let Some(meaning) = meaning else {
        return Vec::new();
    };
    asked(content)
        .iter()
        .filter_map(|question| meaning.vector(question))
        .collect()
}

fn cosine(one: &[f32], other: &[f32]) -> f32 {
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    let norms = (dot(one, one) * dot(other, other)).sqrt();
    if norms > 0.0 { dot(one, other) / norms } else { 0.0 }
}

pub(crate) fn prepare<'a>(
    meaning: Option<&dyn Meaning>,
    shelf: &'a Shelf,
    more: impl Iterator<Item = &'a CardContent>,
) {
    if let Some(meaning) = meaning {
        let contents = held(shelf).map(|(_, content)| content).chain(more);
        let texts: Vec<String> = contents.flat_map(asked).collect();
        meaning.prepare(&texts);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Approved,
    Edited,
    Discarded,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Example {
    pub outcome: Outcome,
    pub proposed: CardContent,
    pub content: CardContent,
}

impl fmt::Debug for Example {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Example({:?})", self.outcome)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guidelines {
    pub rules: &'static [&'static str],
    pub max_question: usize,
    pub max_answer: usize,
    pub per_excerpt: usize,
    pub examples: Vec<Example>,
}

impl Guidelines {
    pub(crate) fn from(shelf: &Shelf) -> Self {
        let mut decided: Vec<&CardDraft> = shelf.drafts.iter().collect();
        decided.sort_by_key(|draft| std::cmp::Reverse((draft.record().updated_at, draft.id())));
        let mut taken: HashMap<u8, usize> = HashMap::new();
        let examples = decided
            .into_iter()
            .filter_map(|draft| {
                let record = draft.record();
                let outcome = match record.state {
                    DraftState::Approved if record.content != record.proposed => Outcome::Edited,
                    DraftState::Approved => Outcome::Approved,
                    DraftState::Discarded => Outcome::Discarded,
                    DraftState::Proposed | DraftState::Edited => return None,
                };
                let count = taken.entry(outcome as u8).or_default();
                *count += 1;
                (*count <= EXAMPLES_PER_OUTCOME).then(|| Example {
                    outcome,
                    proposed: record.proposed.clone(),
                    content: record.content.clone(),
                })
            })
            .collect();
        Self {
            rules: &WRITING_RULES,
            max_question: MAX_QUESTION_CHARS,
            max_answer: MAX_ANSWER_CHARS,
            per_excerpt: MAX_PER_EXCERPT,
            examples,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Accepted {
    pub index: usize,
    pub draft: CardDraft,
    pub similar: Vec<Similar>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rejected {
    pub index: usize,
    pub rejection: Rejection,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Submission {
    pub accepted: Vec<Accepted>,
    pub rejected: Vec<Rejected>,
}

pub struct Screening<'a> {
    pub(crate) space: SpaceId,
    pub(crate) generation: Generation,
    pub(crate) proposals: Vec<Proposal>,
    pub(crate) held: HashSet<SourceRef>,
    pub(crate) now: OffsetDateTime,
    pub(crate) ids: &'a dyn IdGenerator,
    pub(crate) meaning: Option<&'a dyn Meaning>,
    pub(crate) submission: Submission,
}

impl Screening<'_> {
    pub fn judge(&mut self, shelf: &Shelf) -> Vec<CardDraft> {
        let mut index = Index::of(shelf, self.meaning);
        let mut counts: HashMap<SourceRef, usize> = HashMap::new();
        if let Generation::Excerpt { ticket, source, .. } = &self.generation {
            let earlier = shelf
                .drafts
                .iter()
                .filter(|draft| draft.record().ticket == Some(*ticket));
            counts.insert(source.clone(), earlier.count());
        }
        let mut submission = Submission::default();
        for (at, proposal) in self.proposals.iter().enumerate() {
            match self.one(at, proposal, shelf, &index, &mut counts) {
                Ok(draft) => {
                    let similar = index.similar(draft.content(), self.meaning, None);
                    index.add(Target::Draft(draft.id()), draft.content(), self.meaning);
                    submission.accepted.push(Accepted {
                        index: at,
                        draft,
                        similar,
                    });
                }
                Err(rejection) => submission.rejected.push(Rejected { index: at, rejection }),
            }
        }
        let drafts = submission.accepted.iter().map(|one| one.draft.clone()).collect();
        self.submission = submission;
        drafts
    }

    pub fn into_submission(self) -> Submission {
        self.submission
    }

    fn one(
        &self,
        at: usize,
        proposal: &Proposal,
        shelf: &Shelf,
        index: &Index,
        counts: &mut HashMap<SourceRef, usize>,
    ) -> Result<CardDraft, Rejection> {
        if at >= MAX_BATCH {
            return Err(refused(Reason::TooManyInBatch, Field::Card));
        }
        let (source, excerpt, ticket) = self.origin(proposal)?;
        check_draft(&proposal.content)?;
        let asked = keys(&proposal.content);
        let discarded = shelf.drafts.iter().any(|draft| {
            let record = draft.record();
            record.state == DraftState::Discarded
                && record.source == source
                && record.excerpt == excerpt
                && [&record.proposed, &record.content]
                    .iter()
                    .any(|content| keys(content).iter().any(|key| asked.contains(key)))
        });
        if discarded {
            return Err(refused(Reason::Discarded, Field::Card));
        }
        if index.holds(&proposal.content) {
            return Err(refused(Reason::Duplicate, Field::Card));
        }
        let count = counts.entry(source.clone()).or_default();
        if *count >= MAX_PER_EXCERPT {
            return Err(refused(Reason::TooManyForExcerpt, Field::Card));
        }
        *count += 1;
        Ok(CardDraft::restore(DraftRecord {
            id: DraftId::from(self.ids.next_id()),
            space: self.space,
            state: DraftState::Proposed,
            proposed: proposal.content.clone(),
            content: proposal.content.clone(),
            source,
            excerpt,
            ticket,
            card: None,
            created_at: self.now,
            updated_at: self.now,
            revision: 1,
        }))
    }

    fn origin(&self, proposal: &Proposal) -> Result<(SourceRef, Option<Sha256>, Option<Ticket>), Rejection> {
        let named = |reason| refused(reason, Field::Source);
        match &self.generation {
            Generation::Excerpt { ticket, source, hash } => match &proposal.source {
                Some(other) if other != source => Err(named(Reason::ForeignSource)),
                _ => Ok((source.clone(), Some(*hash), Some(*ticket))),
            },
            Generation::Tool => {
                let source = proposal.source.as_ref().ok_or(named(Reason::MissingSource))?;
                if matches!(source, SourceRef::Repository { .. }) {
                    return Err(named(Reason::UnsupportedSource));
                }
                if !self.held.contains(source) {
                    return Err(named(Reason::UnknownSource));
                }
                Ok((source.clone(), None, None))
            }
        }
    }
}
