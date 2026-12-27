#![cfg(test)]

use driving_desktop::reader::messages::{MarkAction, MarkStyle, ReaderCommand, ReaderMessage, parse};
use serde_json::{Value, json};

const FIXTURES: &str = include_str!("../../../web/test/fixtures/reader-messages.json");
const BOOK: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ID: &str = "01920000-0000-7000-8000-000000000001";
const CFI: &str = "epubcfi(/6/4!/4/2,/1:0,/1:9)";

fn examples(side: &str) -> Vec<Value> {
    let fixtures: Value = serde_json::from_str(FIXTURES).expect("fixtures");
    fixtures[side].as_array().expect("side").clone()
}

fn anchor() -> Value {
    json!({ "cfi": CFI, "quote": "trecho", "before": "a", "after": "b", "chapter": "c" })
}

#[test]
fn every_reader_example_is_accepted() {
    for example in examples("reader") {
        assert!(parse(example.clone()).is_ok(), "{example}");
    }
}

#[test]
fn every_command_example_round_trips() {
    for example in examples("host") {
        let command: ReaderCommand = serde_json::from_value(example.clone()).expect("command");
        assert_eq!(serde_json::to_value(command).expect("json"), example);
    }
}

#[test]
fn a_mark_carries_one_of_the_four_colours_or_underline() {
    for (name, style) in [
        ("yellow", MarkStyle::Yellow),
        ("green", MarkStyle::Green),
        ("blue", MarkStyle::Blue),
        ("pink", MarkStyle::Pink),
        ("underline", MarkStyle::Underline),
    ] {
        let message = json!({ "type": "mark", "bookId": BOOK, "anchor": anchor(), "style": name, "note": false });
        let parsed = parse(message).expect("mark");
        assert!(matches!(parsed, ReaderMessage::Mark { style: found, .. } if found == style));
    }
    for name in ["red", "bookmark", "#ff0000", ""] {
        let message = json!({ "type": "mark", "bookId": BOOK, "anchor": anchor(), "style": name, "note": false });
        assert!(parse(message).is_err(), "{name}");
    }
    let remove = json!({ "type": "markCommand", "bookId": BOOK, "id": ID, "action": "remove" });
    assert!(matches!(
        parse(remove),
        Ok(ReaderMessage::MarkCommand {
            action: MarkAction::Remove,
            ..
        })
    ));
}

#[test]
fn every_input_is_bounded() {
    let long = |length: usize| "x".repeat(length);
    let hostile = [
        json!({ "type": "mark", "bookId": BOOK, "style": "yellow", "note": false,
            "anchor": { "cfi": "not a cfi", "quote": "q", "before": "", "after": "", "chapter": "" } }),
        json!({ "type": "mark", "bookId": BOOK, "style": "yellow", "note": false,
            "anchor": { "cfi": format!("epubcfi({})", long(5000)), "quote": "q", "before": "", "after": "", "chapter": "" } }),
        json!({ "type": "mark", "bookId": BOOK, "style": "yellow", "note": false,
            "anchor": { "cfi": CFI, "quote": long(20_001), "before": "", "after": "", "chapter": "" } }),
        json!({ "type": "mark", "bookId": BOOK, "style": "yellow", "note": false,
            "anchor": { "cfi": CFI, "quote": "q", "before": long(513), "after": "", "chapter": "" } }),
        json!({ "type": "opened", "bookId": "curto", "toc": [] }),
        json!({ "type": "opened", "bookId": BOOK,
            "toc": vec![json!({ "label": "a", "target": "b", "depth": 0 }); 2001] }),
        json!({ "type": "opened", "bookId": BOOK, "toc": [{ "label": long(2000), "target": "b", "depth": 0 }] }),
        json!({ "type": "relocated", "bookId": BOOK, "page": anchor(), "fraction": 1.5, "moved": true, "bookmarks": [] }),
        json!({ "type": "relocated", "bookId": BOOK, "page": anchor(), "fraction": 0.5, "moved": true, "bookmarks": ["x"] }),
        json!({ "type": "located", "bookId": BOOK, "id": "1", "cfi": null }),
        json!({ "type": "external", "bookId": BOOK, "url": "javascript:alert(1)" }),
        json!({ "type": "external", "bookId": BOOK, "url": "file:///c:/x" }),
        json!({ "type": "searchResults", "bookId": BOOK, "sequence": 1, "chapter": "",
            "hits": vec![json!({ "cfi": CFI, "before": "", "found": "a", "after": "" }); 501] }),
        json!({ "type": "key", "key": long(65), "ctrl": false, "shift": false }),
        json!({ "type": "ready", "extra": 1 }),
        json!({ "type": "evaluate", "code": "1" }),
        json!("ready"),
    ];
    for message in hostile {
        assert!(
            parse(message.clone()).is_err(),
            "{}",
            &message.to_string()[..80.min(message.to_string().len())]
        );
    }
}
