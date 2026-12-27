use cards::{CardError, CardRepositoryError, DraftRepositoryError, StudiesError};
use classes::{ClassError, ClassEvent};
use kernel::{BlobError, Clock};
use notes::{ExportError, NoteError, NoteRepositoryError, ReachError, TargetError};
use projects::{ProjectError, ProjectRepositoryError};
use reading::{BookRepositoryError, Color, Mark, ReadingError, StudySpacesError};
use spaces::{SpaceError, SpaceRepositoryError};
use sync::{Failure, QueueError, SyncError};

pub fn kind_name(mark: Mark) -> &'static str {
    match mark {
        Mark::Highlight(Color::Yellow) => "Realce amarelo",
        Mark::Highlight(Color::Green) => "Realce verde",
        Mark::Highlight(Color::Blue) => "Realce azul",
        Mark::Highlight(Color::Pink) => "Realce rosa",
        Mark::Underline => "Sublinhado",
        Mark::Bookmark => "Marcador de página",
    }
}

pub fn sentence(text: &str) -> String {
    let mut letters = text.trim_end_matches('.').chars();
    match letters.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), letters.as_str()),
        None => String::new(),
    }
}

// System causes come in whatever language the library or Windows speaks, so they stay out of the screen.
pub fn note_message(error: &NoteError) -> String {
    match error {
        NoteError::Repository(NoteRepositoryError::Storage(_)) => {
            "Não foi possível acessar as notas no banco de dados.".to_owned()
        }
        NoteError::Reach(ReachError::Unavailable(_)) => {
            "Não foi possível consultar as ligações entre espaços.".to_owned()
        }
        NoteError::Blob(BlobError::Storage(_)) => "Não foi possível acessar o arquivo da imagem.".to_owned(),
        NoteError::Export(ExportError::Incomplete {
            path, written, total, ..
        }) => format!(
            "A exportação não terminou: não foi possível gravar “{}”. {written} de {total} arquivo(s) gravado(s).",
            path.0.join(", ")
        ),
        NoteError::Export(ExportError::Target(TargetError::Io(_))) => {
            "Não foi possível gravar na pasta escolhida.".to_owned()
        }
        other => sentence(&other.to_string()),
    }
}

pub fn space_message(error: &SpaceError) -> String {
    match error {
        SpaceError::Repository(SpaceRepositoryError::Storage(_)) => {
            "Não foi possível acessar os espaços no banco de dados.".to_owned()
        }
        other => sentence(&other.to_string()),
    }
}

pub fn project_message(error: &ProjectError) -> String {
    match error {
        ProjectError::Repository(ProjectRepositoryError::Storage(_)) | ProjectError::Lookup(_) => {
            "Não foi possível acessar o projeto no banco de dados.".to_owned()
        }
        other => sentence(&other.to_string()),
    }
}

pub fn class_message(error: &ClassError) -> String {
    match error {
        ClassError::Repository(_) | ClassError::Lookup(_) => {
            "Não foi possível acessar as aulas no banco de dados.".to_owned()
        }
        other => sentence(&other.to_string()),
    }
}

pub fn reading_message(error: &ReadingError) -> String {
    match error {
        ReadingError::Repository(BookRepositoryError::Storage(_)) => {
            "Não foi possível acessar os livros no banco de dados.".to_owned()
        }
        ReadingError::Studies(StudySpacesError::Unavailable(_)) => "Não foi possível consultar o estudo.".to_owned(),
        ReadingError::Blob(BlobError::Storage(_)) => "Não foi possível acessar o arquivo do livro.".to_owned(),
        other => sentence(&other.to_string()),
    }
}

pub fn card_message(error: &CardError) -> String {
    match error {
        CardError::Repository(CardRepositoryError::Storage(_)) => {
            "Não foi possível acessar os cards no banco de dados.".to_owned()
        }
        CardError::Drafts(DraftRepositoryError::Storage(_)) => {
            "Não foi possível acessar os rascunhos no banco de dados.".to_owned()
        }
        CardError::Studies(StudiesError::Unavailable(_)) => "Não foi possível consultar o estudo.".to_owned(),
        other => sentence(&other.to_string()),
    }
}

pub fn sync_message(error: &SyncError) -> String {
    match error {
        SyncError::Cards(error) => card_message(error),
        SyncError::Queue(QueueError::Storage(_)) => "Não foi possível acessar a fila de tarefas.".to_owned(),
        SyncError::Library(_) => "Não foi possível ler o material do estudo.".to_owned(),
        SyncError::Brain(_) => "Não foi possível gravar no brain.".to_owned(),
        SyncError::Settings(_) => "Não foi possível ler ou salvar a configuração.".to_owned(),
        other => sentence(&other.to_string()),
    }
}

pub fn failure_message(failure: Failure) -> &'static str {
    match failure {
        Failure::Quota => "A cota do provedor acabou.",
        Failure::TimedOut => "O provedor não respondeu no tempo limite.",
        Failure::Unavailable => "O provedor não está disponível.",
        Failure::NotAuthenticated => "O provedor não está conectado à assinatura.",
        Failure::UnknownProvider => "O provedor configurado é desconhecido.",
        Failure::InvalidResponse => "O provedor devolveu uma resposta ilegível.",
        Failure::TooLarge => "A resposta do provedor é grande demais.",
        Failure::OffSchema => "A resposta do provedor está fora do formato.",
        Failure::Failed => "O provedor falhou.",
        Failure::SourceGone => "A origem mudou ou foi excluída.",
        Failure::Interrupted => "A geração foi interrompida várias vezes.",
    }
}

// The time of a class as the person lives it; a whole day is a date that no time zone moves.
pub fn class_time(clock: &dyn Clock, event: &ClassEvent) -> String {
    let start = if event.all_day {
        event.start
    } else {
        event.start.to_offset(clock.local_offset(event.start))
    };
    let day = format!("{:02}/{:02}/{}", start.day(), u8::from(start.month()), start.year());
    if event.all_day {
        format!("{day}, o dia todo")
    } else {
        format!("{day} {:02}:{:02}", start.hour(), start.minute())
    }
}
