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
    // `None` while no model is installed: search then works by words only.
    fn installed(&self) -> Option<Model>;
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError>;
    fn release(&self);
}
