use kernel::SpaceId;
use notes::{Document, ExportReport, ExportTarget, NoteError, Notes, Overwrite};
use reading::{MarkedBook, ReadingError};

use crate::library::Library;
use crate::wording::kind_name;

const FOLDER: &str = "livros";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportFailure {
    Notes(NoteError),
    Books(ReadingError),
}

pub fn export_space(
    notes: &Notes<'_>,
    library: &Library,
    space: SpaceId,
    target: &dyn ExportTarget,
    overwrite: Overwrite,
) -> Result<ExportReport, ExportFailure> {
    let marked = match library.reading().marked_books(space) {
        Ok(marked) => marked,
        Err(ReadingError::NotAStudy) => Vec::new(),
        Err(error) => return Err(ExportFailure::Books(error)),
    };
    let documents: Vec<Document> = marked.iter().map(document).collect();
    notes
        .export_with(space, target, overwrite, &documents)
        .map_err(ExportFailure::Notes)
}

fn document(marked: &MarkedBook) -> Document {
    let title = marked.book.title().as_str();
    let authors: Vec<&str> = marked.book.book.authors.iter().map(|author| author.as_str()).collect();
    let authors = authors.join(", ");
    let mut blocks = vec![format!("# {}", escape(title, Place::Heading))];
    let mut name = title.to_owned();
    if !authors.is_empty() {
        let label = if marked.book.book.authors.len() == 1 {
            "Autor"
        } else {
            "Autores"
        };
        blocks.push(format!("{label}: {}", escape(&authors, Place::Inline)));
        name = format!("{title} - {authors}");
    }
    for mark in &marked.marks {
        blocks.push(format!("## {}", kind_name(mark.mark)));
        let anchor = &mark.anchor;
        if !anchor.chapter().trim().is_empty() {
            blocks.push(format!("Capítulo: {}", escape(anchor.chapter(), Place::Inline)));
        }
        if !anchor.quote().trim().is_empty() {
            blocks.extend(paragraphs(anchor.quote()).map(|lines| format!("> {}", lines.join("\\\n> "))));
        }
        if let Some(note) = &mark.note {
            blocks.push("Nota:".to_owned());
            blocks.extend(paragraphs(note.as_str()).map(|lines| lines.join("\\\n")));
        }
    }
    Document {
        folder: FOLDER.to_owned(),
        name,
        body: blocks.join("\n\n") + "\n",
    }
}

// Runs of non-blank lines, escaped; the caller joins them with hard breaks.
fn paragraphs(text: &str) -> impl Iterator<Item = Vec<String>> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut found = vec![Vec::new()];
    for line in text.split('\n') {
        if line.trim().is_empty() {
            found.push(Vec::new());
        } else if let Some(open) = found.last_mut() {
            open.push(escape(line.trim_end(), Place::Line));
        }
    }
    found.into_iter().filter(|lines| !lines.is_empty())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Heading,
    Inline,
    Line,
}

fn escape(text: &str, place: Place) -> String {
    // Four leading spaces would turn the line into a code block.
    let content = text.trim_start_matches([' ', '\t']);
    let indent = "\u{a0}".repeat(text.len() - content.len());
    let chars: Vec<char> = content.chars().collect();
    let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
    let numbered = digits > 0
        && matches!(chars.get(digits), Some('.' | ')'))
        && chars.get(digits + 1).is_none_or(|c| c.is_whitespace());
    let mut escaped = indent;
    for (at, &c) in chars.iter().enumerate() {
        let inside_word =
            at > 0 && chars[at - 1].is_alphanumeric() && chars.get(at + 1).is_some_and(|next| next.is_alphanumeric());
        let marker = match c {
            '\\' | '`' | '*' | '[' | ']' | '<' | '|' | '~' | '$' => true,
            '_' => !inside_word,
            '&' => is_entity(&chars[at + 1..]),
            '#' => place == Place::Heading || (place == Place::Line && at == 0),
            '>' | '-' | '+' | '=' => place == Place::Line && at == 0,
            '.' | ')' => place == Place::Line && numbered && at == digits,
            _ => false,
        };
        if marker {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn is_entity(rest: &[char]) -> bool {
    let name = rest
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == '#')
        .count();
    name > 0 && rest.get(name) == Some(&';')
}
