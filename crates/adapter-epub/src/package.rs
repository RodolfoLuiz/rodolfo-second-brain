use std::collections::BTreeMap;

use reading::{EpubError, Text};

use crate::xml::{Document, Element};

#[derive(Debug)]
struct Item {
    path: Option<String>,
    media_type: String,
    properties: String,
}

#[derive(Debug)]
pub(crate) struct Package {
    pub(crate) title: Option<Text>,
    pub(crate) authors: Vec<Text>,
    pub(crate) language: Option<Text>,
    items: BTreeMap<String, Item>,
    spine: Vec<String>,
    cover_meta: Option<String>,
}

impl Package {
    pub(crate) fn parse(path: &str, bytes: &[u8]) -> Result<Self, EpubError> {
        let document = Document::parse(bytes)?;
        if document.named("package").next().is_none() {
            return Err(EpubError::Corrupt);
        }
        let base = path.rsplit_once('/').map_or("", |(base, _)| base);
        let text = |name: &'static str| -> Vec<Text> {
            document
                .children("metadata")
                .filter(|(found, element)| *found == name && !element.text.trim().is_empty())
                .map(|(_, element)| Text::new(element.text.trim()))
                .collect()
        };
        let attribute = |element: &Element, name: &str| element.attribute(name).unwrap_or_default().to_owned();
        let items = document
            .named("item")
            .map(|item| {
                let entry = Item {
                    path: item.attribute("href").and_then(|href| resolve(base, href)),
                    media_type: attribute(item, "media-type"),
                    properties: attribute(item, "properties"),
                };
                (attribute(item, "id"), entry)
            })
            .collect();
        Ok(Self {
            title: text("title").into_iter().next(),
            authors: text("creator"),
            language: text("language").into_iter().next(),
            items,
            spine: document.named("itemref").map(|item| attribute(item, "idref")).collect(),
            cover_meta: document
                .named("meta")
                .find(|meta| meta.attribute("name") == Some("cover"))
                .and_then(|meta| meta.attribute("content"))
                .map(str::to_owned),
        })
    }

    pub(crate) fn spine_paths(&self) -> impl Iterator<Item = &str> {
        self.spine.iter().filter_map(|id| self.items.get(id)?.path.as_deref())
    }

    // EPUB 3 marks the item itself; EPUB 2 points to it from the metadata.
    pub(crate) fn cover_paths(&self) -> impl Iterator<Item = &str> {
        let marked = self.items.values().filter(|item| {
            let mut properties = item.properties.split_whitespace();
            properties.any(|property| property == "cover-image")
        });
        let pointed = self.cover_meta.as_ref().and_then(|id| self.items.get(id));
        marked.chain(pointed).filter_map(|item| item.path.as_deref())
    }

    pub(crate) fn declares_font(&self, path: &str) -> bool {
        self.items.values().any(|item| {
            let kind = &item.media_type;
            let font = ["font", "opentype", "truetype", "woff"]
                .iter()
                .any(|part| kind.contains(part));
            font && item.path.as_deref() == Some(path)
        })
    }
}

// Turns a relative reference into an archive path; anything remote or leaving the root is None.
pub(crate) fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next()?;
    let scheme = href.split('/').next()?.contains(':');
    if href.is_empty() || href.starts_with('/') || scheme {
        return None;
    }
    let decoded = percent_decode(href)?;
    let mut segments: Vec<&str> = base.split('/').filter(|segment| !segment.is_empty()).collect();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other => segments.push(other),
        }
    }
    Some(segments.join("/"))
}

fn percent_decode(text: &str) -> Option<String> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            decoded.push(byte);
            continue;
        }
        let high = char::from(bytes.next()?).to_digit(16)?;
        let low = char::from(bytes.next()?).to_digit(16)?;
        decoded.push(u8::try_from(high * 16 + low).ok()?);
    }
    String::from_utf8(decoded).ok()
}
