use crate::Model;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EmbedError {
    #[error("o modelo de embeddings não está instalado")]
    Missing,
    #[error("os arquivos do modelo estavam corrompidos e foram descartados")]
    Corrupt,
    #[error("falha ao calcular os vetores: {0}")]
    Failed(String),
}

pub trait Embedder: Send + Sync {
    // The model new content is indexed with; `None` while its files are not here.
    fn installed(&self) -> Option<Model>;
    // Any model still on disk answers, so a question is asked of the one the index uses.
    fn embed(&self, model: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError>;
    fn release(&self);
    // Takes every other model off the disk, never while one of them is computing.
    fn retire(&self, kept: &Model);
}
