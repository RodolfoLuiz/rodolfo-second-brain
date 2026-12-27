use kernel::BlobError;
use notes::{ExportError, NoteError, NoteRepositoryError, ReachError, TargetError};
use reading::{BookRepositoryError, ReadingError, StudySpacesError};
use spaces::{SpaceError, SpaceRepositoryError};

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
