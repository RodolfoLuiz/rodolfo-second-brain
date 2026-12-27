#![cfg(test)]

use driving_desktop::messages::{FrameMessage, HostMessage, parse};
use serde_json::{Value, json};

const EXAMPLES: &str = include_str!("../../../web/test/fixtures/messages.json");

fn examples(side: &str) -> Vec<Value> {
    let all: Value = serde_json::from_str(EXAMPLES).expect("fixtures");
    all[side].as_array().expect("list").clone()
}

#[test]
fn host_examples_round_trip_and_cover_every_type() {
    let mut seen = std::collections::BTreeSet::new();
    for example in examples("host") {
        let message: HostMessage = serde_json::from_value(example.clone()).expect("host message");
        assert_eq!(serde_json::to_value(&message).expect("serialize"), example);
        seen.insert(example["type"].to_string());
    }
    assert_eq!(seen.len(), 11);
}

#[test]
fn frame_examples_are_accepted_and_round_trip() {
    let mut seen = std::collections::BTreeSet::new();
    for example in examples("frame") {
        let message: FrameMessage = parse(example.clone()).expect("frame message");
        assert_eq!(serde_json::to_value(&message).expect("serialize"), example);
        seen.insert(example["type"].to_string());
    }
    assert_eq!(seen.len(), 9);
}

#[test]
fn malformed_and_hostile_input_from_the_island_is_refused() {
    let id = "01920000-0000-7000-8000-000000000001";
    for value in [
        json!(null),
        json!({ "type": "apagar" }),
        json!({ "type": "change", "documentId": "../x", "text": "" }),
        json!({ "type": "change", "documentId": id, "text": "", "extra": 1 }),
        json!({ "type": "change", "documentId": id, "text": "x".repeat(5 * 1024 * 1024) }),
        json!({ "type": "openExternal", "documentId": id, "url": "file:///c:/windows/notepad.exe" }),
        json!({ "type": "openExternal", "documentId": id, "url": "javascript:alert(1)" }),
        json!({ "type": "openExternal", "documentId": id, "url": "https://a.test/ b" }),
        json!({ "type": "storeImage", "documentId": id, "requestId": "image-1", "fileName": "a.svg",
                "mimeType": "image/svg+xml", "dataBase64": "" }),
        json!({ "type": "flushed", "requestId": "a\"b", "documentId": null }),
        json!({ "type": "cardKey", "key": "Delete" }),
        json!({ "type": "presence", "active": "sim" }),
    ] {
        assert!(parse(value.clone()).is_err(), "{:.80}", value.to_string());
    }
}
