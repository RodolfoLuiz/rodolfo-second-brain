use std::ops::Range;

use kernel::Sha256;

use crate::image::REFERENCE_SCHEME;
use crate::{Text, Title};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WikiLink {
    pub title: Title,
    pub alias: Option<Text>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Scan {
    pub links: Vec<WikiLink>,
    pub images: Vec<(Range<usize>, Sha256)>,
}

impl Scan {
    pub fn distinct_links(&self) -> Vec<&WikiLink> {
        let mut seen = std::collections::BTreeSet::new();
        self.links.iter().filter(|link| seen.insert(link.title.key())).collect()
    }
}

#[derive(Default)]
struct Blocks<'a> {
    body: &'a str,
    prose: Option<Range<usize>>,
    fence: Option<(u8, usize, usize)>,
    blank: bool,
    in_list: bool,
    indented: bool,
    scan: Scan,
}

pub(crate) fn scan(body: &str) -> Scan {
    let mut blocks = Blocks {
        body,
        blank: true,
        ..Blocks::default()
    };
    let mut start = 0;
    for line in body.split_inclusive('\n') {
        blocks.line(start, line);
        start += line.len();
    }
    blocks.flush();
    blocks.scan
}

impl Blocks<'_> {
    fn line(&mut self, start: usize, line: &str) {
        let (depth, content) = unquote(line);
        let trimmed = content.trim_start();
        let indent = columns(&content[..content.len() - trimmed.len()]);
        if let Some((mark, length, opened_at)) = self.fence {
            if depth >= opened_at {
                if closes(trimmed, mark, length) {
                    self.fence = None;
                }
                return;
            }
            self.fence = None;
        }
        if trimmed.trim_end().is_empty() {
            self.flush();
            self.blank = true;
            return;
        }
        let code_indent = if self.in_list { 8 } else { 4 };
        if indent >= code_indent && (self.blank || self.indented) {
            self.flush();
            self.indented = true;
            self.blank = false;
            return;
        }
        self.indented = false;
        let item = is_list_item(trimmed);
        if item {
            self.in_list = true;
        } else if self.blank && indent == 0 {
            self.in_list = false;
        }
        self.blank = false;
        let unmarked = if item { after_marker(trimmed) } else { trimmed };
        if let Some((mark, length)) = opens(unmarked) {
            self.flush();
            self.fence = Some((mark, length, depth));
            return;
        }
        let single_line = trimmed.starts_with(['#', '|']);
        if item || single_line {
            self.flush();
        }
        let end = start + line.len();
        let begin = self.prose.as_ref().map_or(start, |prose| prose.start);
        self.prose = Some(begin..end);
        if single_line {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if let Some(prose) = self.prose.take() {
            inline(&self.body[prose.clone()], prose.start, &mut self.scan);
        }
    }
}

fn unquote(line: &str) -> (usize, &str) {
    let mut depth = 0;
    let mut rest = line;
    while let Some(inner) = rest.trim_start_matches(' ').strip_prefix('>') {
        if rest.len() - rest.trim_start_matches(' ').len() > 3 {
            break;
        }
        depth += 1;
        rest = inner.strip_prefix(' ').unwrap_or(inner);
    }
    (depth, rest)
}

fn columns(indent: &str) -> usize {
    indent.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

fn run(text: &[u8], mark: u8) -> usize {
    text.iter().take_while(|byte| **byte == mark).count()
}

fn opens(line: &str) -> Option<(u8, usize)> {
    let mark = *line.as_bytes().first()?;
    let length = run(line.as_bytes(), mark);
    let fence = (mark == b'`' || mark == b'~') && length >= 3;
    // A backtick after a backtick run makes it inline code, not a fence.
    (fence && !(mark == b'`' && line[length..].contains('`'))).then_some((mark, length))
}

fn closes(line: &str, mark: u8, length: usize) -> bool {
    let found = run(line.as_bytes(), mark);
    found >= length && line[found..].trim().is_empty()
}

fn after_marker(line: &str) -> &str {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.get(1..).map_or("", str::trim_start)
}

fn is_list_item(line: &str) -> bool {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let marker = if rest.len() < line.len() {
        rest.starts_with(['.', ')'])
    } else {
        rest.starts_with(['-', '*', '+'])
    };
    marker && rest[1..].starts_with([' ', '\t'])
}

fn inline(text: &str, base: usize, scan: &mut Scan) {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'`' => at = skip_code(bytes, at),
            b'[' if bytes[at..].starts_with(b"[[") => at = wiki_link(text, at, scan),
            b']' if bytes[at..].starts_with(b"](") => {
                if let Some(image) = image_reference(text, at + 2) {
                    scan.images.push((base + image.0.start..base + image.0.end, image.1));
                }
                at += 2;
            }
            _ => at += 1,
        }
    }
}

fn skip_code(bytes: &[u8], at: usize) -> usize {
    let length = run(&bytes[at..], b'`');
    let mut next = at + length;
    while next < bytes.len() {
        let found = run(&bytes[next..], b'`');
        if found == length {
            return next + found;
        }
        next += found.max(1);
    }
    at + length
}

fn wiki_link(text: &str, at: usize, scan: &mut Scan) -> usize {
    let start = at + 2;
    let Some(length) = text[start..].find(['[', ']', '\n']) else {
        return at + 1;
    };
    let end = start + length;
    if !text[end..].starts_with("]]") {
        return at + 1;
    }
    let inner = &text[start..end];
    let (title, alias) = match inner.split_once('|') {
        // Inside tables the pipe has to be written escaped.
        Some((title, alias)) => (title.trim_end_matches('\\'), Some(alias.trim())),
        None => (inner, None),
    };
    if let Ok(title) = Title::new(title) {
        let alias = alias.filter(|alias| !alias.is_empty()).map(Text::new);
        scan.links.push(WikiLink { title, alias });
    }
    end + 2
}

fn image_reference(text: &str, at: usize) -> Option<(Range<usize>, Sha256)> {
    let rest = text.get(at..)?.strip_prefix(REFERENCE_SCHEME)?;
    let hash = rest.get(..64)?.parse().ok()?;
    let ended = rest[64..].starts_with(|c: char| c == ')' || c.is_whitespace());
    ended.then(|| (at..at + REFERENCE_SCHEME.len() + 64, hash))
}
