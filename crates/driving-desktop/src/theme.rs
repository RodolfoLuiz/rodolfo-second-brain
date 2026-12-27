pub const STYLESHEET: &str = include_str!("../assets/app.css");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Background,
    Surface,
    Selected,
    Text,
    Muted,
    Accent,
    Danger,
    Line,
    MarkYellow,
    MarkGreen,
    MarkBlue,
    MarkPink,
}

impl Token {
    const ALL: [Self; 12] = [
        Self::Background,
        Self::Surface,
        Self::Selected,
        Self::Text,
        Self::Muted,
        Self::Accent,
        Self::Danger,
        Self::Line,
        Self::MarkYellow,
        Self::MarkGreen,
        Self::MarkBlue,
        Self::MarkPink,
    ];

    pub fn hex(self) -> &'static str {
        match self {
            Self::Background => "#ffffff",
            Self::Surface => "#f6f8fa",
            Self::Selected => "#d6e6ff",
            Self::Text => "#1a1a1a",
            Self::Muted => "#57606a",
            Self::Accent => "#0550ae",
            Self::Danger => "#a40e26",
            Self::Line => "#d0d7de",
            Self::MarkYellow => "#ffe566",
            Self::MarkGreen => "#8ee6a2",
            Self::MarkBlue => "#91d5fa",
            Self::MarkPink => "#ffa9ce",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Surface => "surface",
            Self::Selected => "selected",
            Self::Text => "text",
            Self::Muted => "muted",
            Self::Accent => "accent",
            Self::Danger => "danger",
            Self::Line => "line",
            Self::MarkYellow => "mark-yellow",
            Self::MarkGreen => "mark-green",
            Self::MarkBlue => "mark-blue",
            Self::MarkPink => "mark-pink",
        }
    }
}

pub const TEXT_PAIRS: &[(Token, Token)] = &[
    (Token::Text, Token::Background),
    (Token::Text, Token::Surface),
    (Token::Text, Token::Selected),
    (Token::Muted, Token::Background),
    (Token::Muted, Token::Surface),
    (Token::Accent, Token::Background),
    (Token::Accent, Token::Surface),
    (Token::Accent, Token::Selected),
    (Token::Danger, Token::Background),
    (Token::Danger, Token::Surface),
    (Token::Background, Token::Accent),
    (Token::Text, Token::MarkYellow),
    (Token::Text, Token::MarkGreen),
    (Token::Text, Token::MarkBlue),
    (Token::Text, Token::MarkPink),
];

pub fn root_variables() -> String {
    let variables: String = Token::ALL
        .iter()
        .map(|token| format!("--{}: {};", token.name(), token.hex()))
        .collect();
    format!(":root {{ {variables} }}")
}
