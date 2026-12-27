#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderStatus {
    Ready { version: String },
    Absent,
    SignedOut { version: String },
    Incompatible { version: Option<String> },
    Unknown,
}

impl ProviderStatus {
    pub fn guidance(&self) -> &'static str {
        match self {
            Self::Ready { .. } => "O Claude Code está pronto.",
            Self::Absent => "O Claude Code não foi encontrado. Instale-o e abra o app de novo.",
            Self::SignedOut { .. } => {
                "O Claude Code não está conectado à sua assinatura. Rode `claude` em um terminal e use /login com a \
                 conta da assinatura."
            }
            Self::Incompatible { .. } => "Esta versão do Claude Code não é compatível. Atualize com `claude update`.",
            Self::Unknown => "Não foi possível verificar o Claude Code. Tente de novo.",
        }
    }
}

// Must not spend quota: it runs whenever the settings are shown.
pub trait ProviderCheck: Send + Sync {
    fn check(&self) -> ProviderStatus;
}
