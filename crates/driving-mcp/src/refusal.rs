use cards::{CardError, DraftRepositoryError};
use classes::ClassError;
use notes::NoteError;
use reading::ReadingError;
use spaces::SpaceError;

use crate::Unavailable;

#[derive(Debug)]
pub(crate) struct Refusal {
    pub code: &'static str,
    pub message: String,
}

pub(crate) const FAILED: &str = "Falha ao acessar os dados. Tente de novo; se continuar, veja o app.";

impl Refusal {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn internal() -> Self {
        Self::new("failed", FAILED)
    }
}

impl From<Unavailable> for Refusal {
    fn from(unavailable: Unavailable) -> Self {
        let (code, message) = match unavailable {
            Unavailable::Missing => (
                "missing",
                "Os dados ainda não existem nesta pasta: abra o app antes de usar o servidor.",
            ),
            Unavailable::Older => (
                "older_version",
                "Os dados estão em um formato anterior ao deste servidor: abra o app para atualizá-los.",
            ),
            Unavailable::Newer => (
                "newer_version",
                "Os dados foram gravados por uma versão mais nova do app: atualize o programa usado pelo servidor.",
            ),
            Unavailable::Restoring => (
                "restoring",
                "Há uma restauração de backup pendente: abra o app para concluí-la.",
            ),
            Unavailable::Failed => ("unavailable", FAILED),
        };
        Self::new(code, message)
    }
}

impl From<NoteError> for Refusal {
    fn from(error: NoteError) -> Self {
        let code = match error {
            NoteError::Repository(_) | NoteError::Reach(_) | NoteError::Blob(_) | NoteError::Export(_) => {
                return Self::internal();
            }
            NoteError::NotFound => "not_found",
            NoteError::Conflict => "conflict",
            NoteError::NotEditableByTool => "not_editable",
            _ => "invalid",
        };
        Self::new(code, capitalized(&error.to_string()))
    }
}

impl From<CardError> for Refusal {
    fn from(error: CardError) -> Self {
        let code = match error {
            CardError::Drafts(DraftRepositoryError::StaleTicket) => {
                return Self::new("stale_task", "A tarefa de geração não está mais em andamento.");
            }
            CardError::Drafts(_)
            | CardError::Origins(_)
            | CardError::Repository(_)
            | CardError::Studies(_)
            | CardError::Scheduler(_) => return Self::internal(),
            _ => "invalid",
        };
        Self::new(code, capitalized(&error.to_string()))
    }
}

impl From<ClassError> for Refusal {
    fn from(error: ClassError) -> Self {
        match error {
            ClassError::NotFound => Self::new("not_found", capitalized(&error.to_string())),
            _ => Self::internal(),
        }
    }
}

impl From<ReadingError> for Refusal {
    fn from(_: ReadingError) -> Self {
        Self::internal()
    }
}

impl From<SpaceError> for Refusal {
    fn from(_: SpaceError) -> Self {
        Self::internal()
    }
}

fn capitalized(message: &str) -> String {
    let mut letters = message.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}.", letters.as_str().trim_end_matches('.'))
}
