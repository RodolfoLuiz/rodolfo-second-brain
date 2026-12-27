use std::str::FromStr;

use kernel::NoteId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_TEXT: usize = 4 * 1024 * 1024;
const MAX_BASE64: usize = notes::MAX_IMAGE_BYTES.div_ceil(3) * 4;
const MAX_NAME: usize = 1024;
const MAX_URL: usize = 2048;
const MAX_ID: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum HostMessage {
    SetDocument {
        document_id: String,
        text: String,
        missing_links: Vec<String>,
    },
    SetMissingLinks {
        document_id: String,
        titles: Vec<String>,
    },
    SetMode {
        mode: ViewMode,
    },
    InsertText {
        document_id: String,
        text: String,
    },
    ImageStored {
        document_id: String,
        request_id: String,
        sha256: String,
    },
    ImageFailed {
        document_id: String,
        request_id: String,
    },
    Flush {
        request_id: String,
    },
    Focus,
    SetTextSize {
        pixels: u8,
    },
    ShowCard {
        question: String,
        answer: Option<String>,
    },
    ShowDraft {
        sides: Vec<String>,
    },
    HideCard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    #[default]
    Edit,
    Preview,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum FrameMessage {
    Ready,
    Change {
        document_id: String,
        text: String,
    },
    Flushed {
        request_id: String,
        document_id: Option<String>,
    },
    StoreImage {
        document_id: String,
        request_id: String,
        file_name: String,
        mime_type: String,
        data_base64: String,
    },
    OpenLink {
        document_id: String,
        title: String,
    },
    OpenExternal {
        document_id: String,
        url: String,
    },
    Key {
        key: String,
        shift: bool,
    },
    CardKey {
        key: String,
    },
    Presence {
        active: bool,
    },
}

pub const CARD_KEYS: [&str; 7] = [" ", "Enter", "1", "2", "3", "4", "u"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invalid;

pub fn parse(value: Value) -> Result<FrameMessage, Invalid> {
    let message: FrameMessage = serde_json::from_value(value).map_err(|_| Invalid)?;
    valid(&message).then_some(message).ok_or(Invalid)
}

pub fn is_web_url(url: &str) -> bool {
    let allowed = ["http://", "https://", "mailto:"];
    url.len() <= MAX_URL
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
        && allowed.iter().any(|scheme| {
            url.get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        })
}

fn valid(message: &FrameMessage) -> bool {
    let note = |id: &str| NoteId::from_str(id).is_ok();
    let token =
        |id: &str| !id.is_empty() && id.len() <= MAX_ID && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    match message {
        FrameMessage::Ready | FrameMessage::Presence { .. } => true,
        FrameMessage::CardKey { key } => CARD_KEYS.contains(&key.as_str()),
        FrameMessage::Change { document_id, text } => note(document_id) && text.len() <= MAX_TEXT,
        FrameMessage::Flushed {
            request_id,
            document_id,
        } => token(request_id) && document_id.as_deref().is_none_or(note),
        FrameMessage::StoreImage {
            document_id,
            request_id,
            file_name,
            mime_type,
            data_base64,
        } => {
            note(document_id)
                && token(request_id)
                && file_name.len() <= MAX_NAME
                && notes::ImageType::from_media_type(mime_type).is_some()
                && data_base64.len() <= MAX_BASE64
        }
        FrameMessage::OpenLink { document_id, title } => note(document_id) && title.len() <= MAX_NAME,
        FrameMessage::OpenExternal { document_id, url } => note(document_id) && is_web_url(url),
        FrameMessage::Key { key, .. } => key.len() <= MAX_ID,
    }
}
