#![cfg(test)]

use driving_desktop::theme::{self, Token};

fn luminance(hex: &str) -> f64 {
    let channel = |at: usize| {
        let value = f64::from(u8::from_str_radix(&hex[at..at + 2], 16).expect("hex")) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
}

fn contrast(one: Token, other: Token) -> f64 {
    let (one, other) = (luminance(one.hex()), luminance(other.hex()));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

#[test]
fn background_is_white() {
    assert_eq!(Token::Background.hex(), "#ffffff");
}

#[test]
fn every_text_pair_reaches_the_minimum_contrast() {
    for (text, surface) in theme::TEXT_PAIRS {
        let ratio = contrast(*text, *surface);
        assert!(ratio >= 4.5, "{text:?} on {surface:?}: {ratio:.2}");
    }
    assert!(contrast(Token::Accent, Token::Background) >= 3.0, "focus ring");
}

#[test]
fn stylesheet_takes_colors_only_from_the_tokens_and_from_checked_pairs() {
    let css = theme::STYLESHEET;
    let hex = css
        .match_indices('#')
        .filter(|(at, _)| css[at + 1..].chars().take(3).all(|c| c.is_ascii_hexdigit()));
    assert_eq!(hex.count(), 0, "literal color in the stylesheet");
    for keyword in ["rgb(", "hsl(", ": white", ": black", ": gray", ": red", ": blue"] {
        assert!(!css.contains(keyword), "{keyword}");
    }
    let root = theme::root_variables();
    let variable = |rule: &str, property: &str| {
        rule.split(';').find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim() == property).then_some(())?;
            value
                .trim()
                .strip_prefix("var(--")?
                .split(')')
                .next()
                .map(str::to_owned)
        })
    };
    let checked = |text: &str, surface: &str| {
        theme::TEXT_PAIRS
            .iter()
            .any(|(one, other)| one.name() == text && other.name() == surface)
    };
    for block in css.split('}') {
        let Some((selector, rule)) = block.split_once('{') else {
            continue;
        };
        for used in rule.split("var(--").skip(1) {
            let name = used.split(')').next().unwrap_or_default();
            assert!(root.contains(&format!("--{name}:")), "{selector}: unknown --{name}");
        }
        let text = variable(rule, "color");
        let surface = variable(rule, "background").unwrap_or_else(|| Token::Background.name().to_owned());
        if let Some(text) = text {
            assert!(
                checked(&text, &surface),
                "{selector}: {text} on {surface} is not a checked pair"
            );
        }
    }
}

#[test]
fn shared_colors_match_the_editor_palette() {
    let palette = include_str!("../../../web/src/palette.ts");
    for (name, token) in [
        ("background", Token::Background),
        ("text", Token::Text),
        ("muted", Token::Muted),
        ("link", Token::Accent),
        ("missing", Token::Danger),
        ("selection", Token::Selected),
        ("codeBackground", Token::Surface),
    ] {
        assert!(palette.contains(&format!("{name}: \"{}\"", token.hex())), "{name}");
    }
}

#[test]
fn every_button_text_color_is_checked_on_the_hover_background() {
    assert!(theme::STYLESHEET.contains("button:hover {\n  background: var(--surface);"));
    for text in [Token::Text, Token::Muted, Token::Accent, Token::Danger] {
        assert!(theme::TEXT_PAIRS.contains(&(text, Token::Surface)), "{text:?}");
    }
}

#[test]
fn the_reader_page_shows_the_same_mark_colors_as_the_app() {
    let reader = include_str!("../../../web/src/reader/reader.css");
    for token in [Token::MarkYellow, Token::MarkGreen, Token::MarkBlue, Token::MarkPink] {
        assert!(reader.contains(&format!("background: {};", token.hex())), "{token:?}");
        assert!(theme::TEXT_PAIRS.contains(&(Token::Text, token)), "{token:?}");
    }
}
