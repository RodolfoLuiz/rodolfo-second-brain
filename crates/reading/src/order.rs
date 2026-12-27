use std::cmp::Ordering;

use kernel::Cfi;

// One list of (step index, character offset) for each document the path goes through.
type Path = Vec<Vec<(u32, u32)>>;

pub(crate) fn book_order(one: &Cfi, other: &Cfi) -> Ordering {
    ends(one).cmp(&ends(other))
}

fn ends(cfi: &Cfi) -> (Path, Path) {
    let text = cfi.as_str();
    let body = text.strip_prefix("epubcfi(").and_then(|rest| rest.strip_suffix(')'));
    let parts = split(body.unwrap_or_default());
    match parts.as_slice() {
        [parent, start, end] => (path(&format!("{parent}{start}")), path(&format!("{parent}{end}"))),
        _ => (path(body.unwrap_or_default()), path(body.unwrap_or_default())),
    }
}

// Splits a range into parent, start and end, skipping the text inside brackets.
fn split(body: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let (mut bracket, mut escaped) = (false, false);
    for c in body.chars() {
        match c {
            _ if escaped => escaped = false,
            '^' => escaped = true,
            '[' => bracket = true,
            ']' => bracket = false,
            ',' if !bracket => {
                parts.push(String::new());
                continue;
            }
            _ if bracket => {}
            c => {
                if let Some(part) = parts.last_mut() {
                    part.push(c);
                }
            }
        }
    }
    parts
}

fn path(text: &str) -> Path {
    let number = |digits: &str| {
        let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
        digits[..end].parse().unwrap_or(0)
    };
    split(text)
        .concat()
        .split('!')
        .map(|document| {
            document
                .split('/')
                .filter(|step| !step.is_empty())
                .map(|step| {
                    let (index, offset) = step.split_once(':').unwrap_or((step, ""));
                    (number(index), number(offset))
                })
                .collect()
        })
        .collect()
}
