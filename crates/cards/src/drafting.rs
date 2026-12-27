use std::collections::HashSet;

use kernel::{CardId, Clock, DraftId, IdGenerator, SpaceId};

use crate::proposal::Index;
use crate::service::now;
use crate::{
    Card, CardContent, CardDraft, CardError, DraftInbox, DraftRepository, Field, Generation, Guidelines, MAX_BATCH,
    Origins, Proposal, Reason, Rejection, Screening, Shelf, Similar, Studies, StudyState, Submission, Target,
    check_draft,
};

#[derive(Clone, Copy)]
pub struct ProposalPorts<'a> {
    pub inbox: &'a dyn DraftInbox,
    pub studies: &'a dyn Studies,
    pub origins: &'a dyn Origins,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Proposals<'a> {
    ports: ProposalPorts<'a>,
}

impl<'a> Proposals<'a> {
    pub fn new(ports: ProposalPorts<'a>) -> Self {
        Self { ports }
    }

    pub fn submit(
        &self,
        space: SpaceId,
        generation: Generation,
        proposals: Vec<Proposal>,
    ) -> Result<Submission, CardError> {
        let mut screening = self.screening(space, generation, proposals)?;
        self.ports.inbox.add(space, &mut |shelf| screening.judge(shelf))?;
        Ok(screening.into_submission())
    }

    pub fn screening(
        &self,
        space: SpaceId,
        generation: Generation,
        proposals: Vec<Proposal>,
    ) -> Result<Screening<'a>, CardError> {
        writable(self.ports.studies, space)?;
        let mut held = HashSet::new();
        if generation == Generation::Tool {
            for source in proposals.iter().take(MAX_BATCH).filter_map(|one| one.source.as_ref()) {
                if !held.contains(source) && self.ports.origins.holds(space, source)? {
                    held.insert(source.clone());
                }
            }
        }
        Ok(Screening {
            space,
            generation,
            proposals,
            held,
            now: now(self.ports.clock),
            ids: self.ports.ids,
            submission: Submission::default(),
        })
    }

    pub fn guidelines(&self, space: SpaceId) -> Result<Guidelines, CardError> {
        readable(self.ports.studies, space)?;
        Ok(Guidelines::from(&self.ports.inbox.shelf(space)?))
    }

    pub fn similar(&self, space: SpaceId, content: &CardContent) -> Result<Vec<Similar>, CardError> {
        readable(self.ports.studies, space)?;
        Ok(Index::of(&self.ports.inbox.shelf(space)?).similar(content, None))
    }

    pub fn similar_contents(
        &self,
        space: SpaceId,
        content: &CardContent,
    ) -> Result<Vec<(Similar, CardContent)>, CardError> {
        readable(self.ports.studies, space)?;
        let shelf = self.ports.inbox.shelf(space)?;
        let found = Index::of(&shelf).similar(content, None);
        let text = |target| match target {
            Target::Card(id) => shelf.cards.iter().find(|card| card.id == id).map(|card| &card.content),
            Target::Draft(id) => shelf
                .drafts
                .iter()
                .find(|draft| draft.id() == id)
                .map(CardDraft::content),
        };
        Ok(found
            .into_iter()
            .filter_map(|similar| Some((similar, text(similar.target)?.clone())))
            .collect())
    }
}

#[derive(Clone, Copy)]
pub struct DraftingPorts<'a> {
    pub drafts: &'a dyn DraftRepository,
    pub studies: &'a dyn Studies,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Drafting<'a> {
    ports: DraftingPorts<'a>,
}

impl<'a> Drafting<'a> {
    pub fn new(ports: DraftingPorts<'a>) -> Self {
        Self { ports }
    }

    pub fn list(&self, space: SpaceId) -> Result<Vec<CardDraft>, CardError> {
        readable(self.ports.studies, space)?;
        Ok(self.ports.drafts.drafts(space)?)
    }

    pub fn similar_to(&self, space: SpaceId, id: DraftId) -> Result<Vec<Similar>, CardError> {
        readable(self.ports.studies, space)?;
        let draft = self.held(space, id)?;
        let shelf = self.ports.drafts.shelf(space)?;
        Ok(Index::of(&shelf).similar(draft.content(), Some(Target::Draft(id))))
    }

    pub fn edit(
        &self,
        space: SpaceId,
        id: DraftId,
        revision: u64,
        content: CardContent,
    ) -> Result<CardDraft, CardError> {
        writable(self.ports.studies, space)?;
        let mut draft = self.current(space, id, revision)?;
        draft.edit(content, now(self.ports.clock))?;
        check_draft(draft.content()).map_err(CardError::Rejected)?;
        self.ports.drafts.save(&draft, revision)?;
        Ok(draft)
    }

    pub fn approve(&self, space: SpaceId, id: DraftId, revision: u64) -> Result<Card, CardError> {
        writable(self.ports.studies, space)?;
        let mut draft = self.current(space, id, revision)?;
        let at = now(self.ports.clock);
        let card = CardId::from(self.ports.ids.next_id());
        draft.approve(card, at)?;
        check_draft(draft.content()).map_err(CardError::Rejected)?;
        let shelf = Shelf {
            cards: self.ports.drafts.shelf(space)?.cards,
            drafts: Vec::new(),
        };
        if Index::of(&shelf).holds(draft.content()) {
            return Err(CardError::Rejected(Rejection {
                reason: Reason::Duplicate,
                field: Field::Card,
            }));
        }
        let card = Card {
            id: card,
            space,
            content: draft.content().clone(),
            source: Some(draft.source().clone()),
            suspended: false,
            created_at: at,
            updated_at: at,
            deleted_at: None,
            revision: 1,
        };
        self.ports.drafts.approve(&draft, revision, &card)?;
        Ok(card)
    }

    pub fn discard(&self, space: SpaceId, id: DraftId, revision: u64) -> Result<(), CardError> {
        writable(self.ports.studies, space)?;
        let mut draft = self.current(space, id, revision)?;
        draft.discard(now(self.ports.clock))?;
        Ok(self.ports.drafts.save(&draft, revision)?)
    }

    fn held(&self, space: SpaceId, id: DraftId) -> Result<CardDraft, CardError> {
        self.ports.drafts.find(space, id)?.ok_or(CardError::DraftNotFound)
    }

    fn current(&self, space: SpaceId, id: DraftId, revision: u64) -> Result<CardDraft, CardError> {
        let draft = self.held(space, id)?;
        if !draft.state().is_pending() {
            return Err(CardError::DraftDecided);
        }
        if draft.revision() != revision {
            return Err(CardError::Conflict);
        }
        Ok(draft)
    }
}

fn readable(studies: &dyn Studies, space: SpaceId) -> Result<StudyState, CardError> {
    match studies.state(space)? {
        StudyState::NotStudy => Err(CardError::NotAStudy),
        state => Ok(state),
    }
}

fn writable(studies: &dyn Studies, space: SpaceId) -> Result<(), CardError> {
    match readable(studies, space)? {
        StudyState::ArchivedStudy => Err(CardError::SpaceArchived),
        _ => Ok(()),
    }
}
