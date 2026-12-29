use std::fmt;

use kernel::{ClassId, SpaceId};

use crate::{CoverType, Text};

#[derive(Clone, PartialEq, Eq)]
pub struct CoverImage {
    pub kind: CoverType,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for CoverImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CoverImage({:?}, {} bytes)", self.kind, self.bytes.len())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpubInfo {
    pub title: Option<Text>,
    pub authors: Vec<Text>,
    pub language: Option<Text>,
    pub cover: Option<CoverImage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drm {
    AdobeAdept,
    AppleFairPlay,
    ReadiumLcp,
    Unknown,
}

impl fmt::Display for Drm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AdobeAdept => "Adobe ADEPT",
            Self::AppleFairPlay => "Apple FairPlay",
            Self::ReadiumLcp => "Readium LCP",
            Self::Unknown => "esquema desconhecido",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EpubError {
    #[error("o arquivo não é um EPUB")]
    NotEpub,
    #[error("o EPUB está corrompido ou incompleto")]
    Corrupt,
    #[error("o livro é protegido por DRM ({0}) e não pode ser aberto")]
    Drm(Drm),
    #[error("o arquivo foi recusado por segurança: há um caminho interno inválido ou que tenta sair do livro")]
    UnsafePath,
    #[error("o arquivo foi recusado por segurança: há entradas repetidas ou sobrepostas")]
    OverlappingEntries,
    #[error("o arquivo passa do limite de 200 MiB")]
    FileTooLarge,
    #[error("o arquivo foi recusado por segurança: o conteúdo compactado passa dos limites de tamanho ou quantidade")]
    LimitExceeded,
    #[error("o EPUB usa um recurso de compactação que o app não aceita")]
    Unsupported,
}

pub trait EpubInspector: Send + Sync {
    fn inspect(&self, bytes: &[u8]) -> Result<EpubInfo, EpubError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceState {
    ActiveStudy,
    ArchivedStudy,
    NotStudy,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StudySpacesError {
    #[error("espaço não encontrado")]
    NotFound,
    #[error("falha ao consultar os espaços: {0}")]
    Unavailable(String),
}

pub trait StudySpaces: Send + Sync {
    fn state(&self, space: SpaceId) -> Result<SpaceState, StudySpacesError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha ao consultar as aulas: {0}")]
pub struct StudyClassesError(pub String);

pub trait StudyClasses: Send + Sync {
    // False for a class that does not exist, belongs to another study or is still disputed.
    fn holds(&self, study: SpaceId, class: ClassId) -> Result<bool, StudyClassesError>;
}
