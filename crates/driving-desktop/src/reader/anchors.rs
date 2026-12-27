use reading::{Anchor, Location, Mark, locate, quote_matches};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    Missing,
    Ambiguous,
}

pub fn matches(anchor: &Anchor, mark: Mark, text: Option<&str>) -> bool {
    text.is_some_and(|text| (mark == Mark::Bookmark && anchor.quote().trim().is_empty()) || quote_matches(text, anchor))
}

// The reader counts in UTF-16, as JavaScript does.
pub fn relocate(anchor: &Anchor, sections: &[String]) -> Result<(usize, usize, usize), Lost> {
    let texts: Vec<&str> = sections.iter().map(String::as_str).collect();
    match locate(&texts, anchor) {
        Location::Found(passage) => {
            let text = sections.get(passage.section).ok_or(Lost::Missing)?;
            let units = |end: usize| text.get(..end).map(|head| head.encode_utf16().count());
            let start = units(passage.range.start).ok_or(Lost::Missing)?;
            let end = units(passage.range.end).ok_or(Lost::Missing)?;
            Ok((passage.section, start, end))
        }
        Location::Ambiguous(_) => Err(Lost::Ambiguous),
        Location::Missing => Err(Lost::Missing),
    }
}
