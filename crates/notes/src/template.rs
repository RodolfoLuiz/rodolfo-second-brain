use kernel::TemplateId;
use time::OffsetDateTime;

use crate::Title;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinTemplate {
    MyNotes,
    Exercises,
}

impl BuiltinTemplate {
    pub const ALL: [Self; 2] = [Self::MyNotes, Self::Exercises];

    pub fn name(self) -> &'static str {
        match self {
            Self::MyNotes => "Minhas notas",
            Self::Exercises => "Exercícios",
        }
    }

    pub fn body(self) -> &'static str {
        match self {
            Self::MyNotes => {
                "# {{titulo}}\nData: {{data}}\n\n## Ideias principais (com as minhas palavras)\n\n\
                 ## Fórmulas e código\n\n## O que não entendi\n\n## Quero lembrar disto (vira card)\n"
            }
            Self::Exercises => {
                "# {{titulo}}\nData: {{data}}\nLivro / capítulo:\n\n## Exercício 1\n**Minha resposta:**\n\n"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateRef {
    Builtin(BuiltinTemplate),
    Custom(TemplateId),
}

pub(crate) fn fill(body: &str, title: &Title, local_now: OffsetDateTime) -> String {
    let (year, month, day) = local_now.to_calendar_date();
    let date = format!("{year:04}-{:02}-{day:02}", u8::from(month));
    // The title goes last, so placeholders typed inside it stay as written.
    body.replace("{{data}}", &date).replace("{{titulo}}", title.as_str())
}
