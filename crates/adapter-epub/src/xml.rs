use quick_xml::XmlVersion;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use reading::EpubError;

const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 100_000;

#[derive(Debug, Default)]
pub(crate) struct Element {
    name: String,
    parent: Option<usize>,
    attributes: Vec<(String, String)>,
    pub(crate) text: String,
}

impl Element {
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }
}

// Elements are kept flat, in document order, and names lose their namespace prefix.
#[derive(Debug)]
pub(crate) struct Document(Vec<Element>);

impl Document {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, EpubError> {
        let text = decode(bytes)?;
        let mut reader = Reader::from_str(&text);
        let mut elements: Vec<Element> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        loop {
            match reader.read_event().map_err(|_| EpubError::Corrupt)? {
                Event::Start(start) => {
                    let index = push(&mut elements, &open, &start)?;
                    open.push(index);
                }
                Event::Empty(start) => {
                    push(&mut elements, &open, &start)?;
                }
                Event::End(_) => {
                    open.pop().ok_or(EpubError::Corrupt)?;
                }
                Event::Text(content) => append(&mut elements, &open, &content),
                Event::CData(content) => append(&mut elements, &open, &content),
                Event::GeneralRef(reference) => {
                    let character = reference.resolve_char_ref().map_err(|_| EpubError::Corrupt)?;
                    match character {
                        Some(character) => append(&mut elements, &open, character.encode_utf8(&mut [0; 4])),
                        None => {
                            let value = resolve_predefined_entity(&reference).ok_or(EpubError::Corrupt)?;
                            append(&mut elements, &open, value);
                        }
                    }
                }
                // An internal subset could declare entities; an external identifier is never fetched.
                Event::DocType(doctype) if doctype.contains('[') => return Err(EpubError::Corrupt),
                Event::Eof => break,
                _ => {}
            }
        }
        let complete = open.is_empty() && !elements.is_empty();
        complete.then_some(Self(elements)).ok_or(EpubError::Corrupt)
    }

    pub(crate) fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.0.iter().filter(move |element| element.name == name)
    }

    pub(crate) fn children<'a>(&'a self, parent: &'a str) -> impl Iterator<Item = (&'a str, &'a Element)> {
        self.0.iter().filter_map(move |element| {
            let owner = &self.0[element.parent?];
            (owner.name == parent).then_some((element.name.as_str(), element))
        })
    }

    // The first element called `name` anywhere below the one at `ancestor`.
    pub(crate) fn within<'a>(&'a self, ancestor: &'a Element, name: &'a str) -> Option<&'a Element> {
        self.named(name).find(|element| {
            let mut parent = element.parent;
            while let Some(index) = parent {
                if std::ptr::eq(&self.0[index], ancestor) {
                    return true;
                }
                parent = self.0[index].parent;
            }
            false
        })
    }
}

fn push(elements: &mut Vec<Element>, open: &[usize], start: &BytesStart<'_>) -> Result<usize, EpubError> {
    if open.len() >= MAX_DEPTH || elements.len() >= MAX_ELEMENTS {
        return Err(EpubError::LimitExceeded);
    }
    let mut attributes = Vec::new();
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|_| EpubError::Corrupt)?;
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| EpubError::Corrupt)?;
        attributes.push((attribute.key.local_name().into_inner().to_owned(), value.into_owned()));
    }
    elements.push(Element {
        name: start.local_name().into_inner().to_owned(),
        parent: open.last().copied(),
        attributes,
        text: String::new(),
    });
    Ok(elements.len() - 1)
}

fn append(elements: &mut [Element], open: &[usize], content: &str) {
    if let Some(&index) = open.last() {
        elements[index].text.push_str(content);
    }
}

fn decode(bytes: &[u8]) -> Result<String, EpubError> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, remainder) = rest.as_chunks::<2>();
        if !remainder.is_empty() {
            return Err(EpubError::Corrupt);
        }
        let units: Vec<u16> = pairs.iter().map(|pair| unit(*pair)).collect();
        String::from_utf16(&units).map_err(|_| EpubError::Corrupt)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
            String::from_utf8(bytes.to_vec()).map_err(|_| EpubError::Corrupt)
        }
    }
}
