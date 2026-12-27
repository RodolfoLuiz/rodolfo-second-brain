use crate::{
    CardRepositoryError, Decided, DraftRepositoryError, OriginsError, Rejection, SchedulerError, StudiesError,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CardError {
    #[error("espaço não encontrado")]
    SpaceNotFound,
    #[error("o espaço está arquivado; reative-o para continuar")]
    SpaceArchived,
    #[error("cards só podem ser usados em estudos")]
    NotAStudy,
    #[error("card não encontrado neste estudo")]
    CardNotFound,
    #[error("o card está suspenso")]
    Suspended,
    #[error("esse card ainda não está na hora de ser revisado")]
    NotDue,
    #[error("o card ficou aberto tempo demais; abra-o de novo antes de responder")]
    PresentationExpired,
    #[error("o card foi alterado ou respondido por outra gravação; recarregue antes de continuar")]
    Conflict,
    #[error("não há resposta para desfazer")]
    NothingToUndo,
    #[error("só é possível desfazer respostas dadas no dia de estudo atual")]
    UndoTooOld,
    #[error("a frente do card não pode ficar vazia")]
    EmptyFront,
    #[error("o verso do card não pode ficar vazio")]
    EmptyBack,
    #[error("um card de lacuna precisa de ao menos uma lacuna, escrita como {{{{c1::resposta}}}}")]
    NoCloze,
    #[error("há uma lacuna mal formada: use {{{{c1::resposta}}}} ou {{{{c1::resposta::dica}}}}, sem aninhar")]
    InvalidCloze,
    #[error("retenção de 97% ou mais é recusada: a carga de revisão ficaria excessiva")]
    RetentionTooHigh,
    #[error("retenção abaixo de 70% é recusada: você esqueceria demais entre as revisões")]
    RetentionTooLow,
    #[error("o passo de aprendizado precisa ser menor que um dia")]
    StepTooLong,
    #[error("o passo de aprendizado precisa ter ao menos um minuto")]
    StepTooShort,
    #[error("rascunho não encontrado neste estudo")]
    DraftNotFound,
    #[error("o rascunho já foi aprovado ou descartado")]
    DraftDecided,
    #[error("{0}")]
    Rejected(Rejection),
    #[error("{0}")]
    Drafts(DraftRepositoryError),
    #[error("{0}")]
    Origins(#[from] OriginsError),
    #[error("{0}")]
    Scheduler(#[from] SchedulerError),
    #[error("{0}")]
    Repository(CardRepositoryError),
    #[error("{0}")]
    Studies(StudiesError),
}

impl From<CardRepositoryError> for CardError {
    fn from(error: CardRepositoryError) -> Self {
        match error {
            CardRepositoryError::Conflict => Self::Conflict,
            CardRepositoryError::NotFound => Self::CardNotFound,
            other => Self::Repository(other),
        }
    }
}

impl From<DraftRepositoryError> for CardError {
    fn from(error: DraftRepositoryError) -> Self {
        match error {
            DraftRepositoryError::Conflict => Self::Conflict,
            DraftRepositoryError::NotFound => Self::DraftNotFound,
            other => Self::Drafts(other),
        }
    }
}

impl From<Decided> for CardError {
    fn from(_: Decided) -> Self {
        Self::DraftDecided
    }
}

impl From<StudiesError> for CardError {
    fn from(error: StudiesError) -> Self {
        match error {
            StudiesError::NotFound => Self::SpaceNotFound,
            other => Self::Studies(other),
        }
    }
}
