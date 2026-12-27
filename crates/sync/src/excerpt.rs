use std::collections::HashSet;

use kernel::Sha256;
use sha2::Digest;

pub const EXCERPT_MIN_CHARS: usize = 400;
pub const EXCERPT_TARGET_CHARS: usize = 1_600;
pub const EXCERPT_LIMIT_CHARS: usize = 2_400;
pub const MAX_BLOCK_CHARS: usize = 20_000;
// Changing how blocks are read or normalized requires a new version: every excerpt would be processed again.
const VERSION: &[u8] = b"excerpt-v1\n";
const SEPARATOR: &str = "\n\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub hash: Sha256,
    pub headings: Vec<String>,
    pub body: String,
}

#[derive(Debug, Clone, Default)]
pub struct Split {
    pub chunks: Vec<Chunk>,
    pub oversize: usize,
}

struct Run {
    headings: Vec<String>,
    blocks: Vec<String>,
}

pub(crate) fn digest(body: &str) -> Sha256 {
    hashed(&[body.to_owned()])
}

fn hashed(blocks: &[String]) -> Sha256 {
    let mut hasher = sha2::Sha256::new();
    hasher.update(VERSION);
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            hasher.update(SEPARATOR);
        }
        hasher.update(block);
    }
    Sha256::from_bytes(hasher.finalize().into())
}

fn length(block: &str) -> usize {
    block.chars().count()
}

fn chunk(run: &Run, from: usize, to: usize) -> Chunk {
    Chunk {
        hash: hashed(&run.blocks[from..to]),
        headings: run.headings.clone(),
        body: run.blocks[from..to].join(SEPARATOR),
    }
}

fn ends(blocks: &[String], from: usize, limit: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut total = 0;
    blocks[from..].iter().enumerate().map_while(move |(offset, block)| {
        total += length(block) + if offset > 0 { SEPARATOR.len() } else { 0 };
        (offset == 0 || total <= limit).then_some((from + offset + 1, total))
    })
}

fn matched(blocks: &[String], known: &HashSet<Sha256>) -> Vec<Option<usize>> {
    let mut covered = vec![0; blocks.len() + 1];
    let mut taken = vec![None; blocks.len()];
    for from in (0..blocks.len()).rev() {
        covered[from] = covered[from + 1];
        for (to, size) in ends(blocks, from, EXCERPT_LIMIT_CHARS) {
            if size + covered[to] >= covered[from] && known.contains(&hashed(&blocks[from..to])) {
                covered[from] = size + covered[to];
                taken[from] = Some(to);
            }
        }
    }
    taken
}

fn pack(run: &Run, from: usize, to: usize, chunks: &mut Vec<Chunk>) {
    let gap = &run.blocks[..to];
    let fits = |start: usize, limit: usize| ends(gap, start, limit).last().map_or(to, |(end, _)| end);
    if from == to {
        return;
    }
    if fits(from, EXCERPT_LIMIT_CHARS) == to {
        chunks.push(chunk(run, from, to));
        return;
    }
    let mut pieces = Vec::new();
    let mut start = from;
    while start < to {
        let end = fits(start, EXCERPT_TARGET_CHARS);
        pieces.push((start, end));
        start = end;
    }
    if let [.., (before, _), (last, end)] = pieces[..]
        && length(&gap[last..end].join(SEPARATOR)) < EXCERPT_MIN_CHARS
        && fits(before, EXCERPT_LIMIT_CHARS) == end
    {
        pieces.truncate(pieces.len() - 2);
        pieces.push((before, end));
    }
    chunks.extend(pieces.into_iter().map(|(start, end)| chunk(run, start, end)));
}

pub fn split(markdown: &str, known: &HashSet<Sha256>) -> Split {
    let (runs, oversize) = runs(markdown);
    let mut chunks = Vec::new();
    for run in &runs {
        let taken = matched(&run.blocks, known);
        let (mut at, mut gap) = (0, 0);
        while at < run.blocks.len() {
            match taken[at] {
                Some(to) => {
                    pack(run, gap, at, &mut chunks);
                    chunks.push(chunk(run, at, to));
                    at = to;
                    gap = to;
                }
                None => at += 1,
            }
        }
        pack(run, gap, at, &mut chunks);
    }
    Split { chunks, oversize }
}

pub fn find_excerpt(markdown: &str, hash: Sha256) -> Option<Chunk> {
    let (runs, _) = runs(markdown);
    runs.iter().find_map(|run| {
        (0..run.blocks.len()).find_map(|from| {
            ends(&run.blocks, from, EXCERPT_LIMIT_CHARS)
                .find(|(to, _)| hashed(&run.blocks[from..*to]) == hash)
                .map(|(to, _)| chunk(run, from, to))
        })
    })
}

fn runs(markdown: &str) -> (Vec<Run>, usize) {
    let text = markdown.replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut runs = Vec::new();
    let mut oversize = 0;
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut blocks = Vec::new();
    let close = |runs: &mut Vec<Run>, headings: &[(usize, String)], blocks: &mut Vec<String>| {
        if !blocks.is_empty() {
            runs.push(Run {
                headings: headings.iter().map(|(_, title)| title.clone()).collect(),
                blocks: std::mem::take(blocks),
            });
        }
    };
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        if line.trim().is_empty() {
            at += 1;
        } else if let Some((level, title)) = heading(line) {
            close(&mut runs, &headings, &mut blocks);
            headings.retain(|(known, _)| *known < level);
            headings.push((level, title));
            at += 1;
        } else {
            let (block, next) = block(&lines, at);
            at = next;
            if length(&block) > MAX_BLOCK_CHARS {
                close(&mut runs, &headings, &mut blocks);
                oversize += 1;
            } else {
                blocks.push(block);
            }
        }
    }
    close(&mut runs, &headings, &mut blocks);
    (runs, oversize)
}

fn heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim_start();
    let level = trimmed.len() - trimmed.trim_start_matches('#').len();
    let rest = &trimmed[level..];
    let valid =
        line.len() - trimmed.len() < 4 && (1..=6).contains(&level) && (rest.is_empty() || rest.starts_with(' '));
    valid.then(|| (level, rest.trim().trim_end_matches('#').trim_end().to_owned()))
}

fn fence(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let mark = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let count = trimmed.chars().take_while(|c| *c == mark).count();
    (count >= 3).then_some((mark, count))
}

fn after_fence(lines: &[&str], at: usize, (mark, count): (char, usize)) -> usize {
    let closes = |line: &&str| {
        let line = line.trim();
        line.chars().all(|c| c == mark) && line.len() >= count
    };
    let found = lines[at + 1..].iter().position(closes);
    found.map_or(lines.len(), |offset| at + offset + 2)
}

fn list_item(line: &str) -> bool {
    let trimmed = line.trim_start();
    let digits = trimmed.len() - trimmed.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = &trimmed[digits..];
    match digits {
        0 => ["- ", "* ", "+ "].iter().any(|mark| trimmed.starts_with(mark)),
        1..=9 => rest.starts_with(". ") || rest.starts_with(") "),
        _ => false,
    }
}

fn indented(line: &str) -> bool {
    line.starts_with("  ") || line.starts_with('\t')
}

fn open_math(block: &[&str]) -> bool {
    let dollars: usize = block.iter().map(|line| line.matches("$$").count()).sum();
    let brackets = |mark: &str| block.iter().filter(|line| line.trim() == mark).count();
    dollars % 2 == 1 || brackets("\\[") > brackets("\\]")
}

fn closes_math(line: &&str) -> bool {
    line.contains("$$") || line.trim() == "\\]"
}

fn verbatim(lines: &[&str]) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for line in lines {
        let line = line.trim_end();
        if !(line.is_empty() && kept.last().is_some_and(|last| last.is_empty())) {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|last| last.is_empty()) {
        kept.pop();
    }
    kept.join("\n")
}

fn block(lines: &[&str], start: usize) -> (String, usize) {
    let first = lines[start];
    if let Some(opening) = fence(first) {
        let end = after_fence(lines, start, opening);
        return (lines[start..end].join("\n").trim_end().to_owned(), end);
    }
    if first.starts_with("    ") || first.starts_with('\t') {
        let mut end = start + 1;
        while end < lines.len() && (lines[end].trim().is_empty() || lines[end].starts_with("    ")) {
            end += 1;
        }
        return (lines[start..end].join("\n").trim_end().to_owned(), end);
    }
    let list = list_item(first);
    let mut end = start + 1;
    while end < lines.len() {
        let line = lines[end];
        if open_math(&lines[start..end]) && lines[end..].iter().any(closes_math) {
            end += 1;
        } else if list && let Some(opening) = fence(line).filter(|_| indented(line)) {
            end = after_fence(lines, end, opening);
        } else if line.trim().is_empty() {
            let next = lines[end..].iter().position(|line| !line.trim().is_empty());
            let next = next.map(|offset| lines[end + offset]);
            if !(list && next.is_some_and(|line| list_item(line) || indented(line))) {
                break;
            }
            end += 1;
        } else if heading(line).is_some() || fence(line).is_some() || (!list && list_item(line)) {
            break;
        } else {
            end += 1;
        }
    }
    let block = &lines[start..end];
    let trimmed = first.trim_start();
    let table = block
        .get(1)
        .is_some_and(|line| line.contains('-') && line.contains('|') && line.chars().all(|c| "|-: \t".contains(c)));
    let shaped = list
        || table
        || trimmed.starts_with(['|', '>'])
        || block.iter().any(|line| line.contains("$$") || line.trim() == "\\[");
    let text = if shaped {
        verbatim(block)
    } else {
        block
            .iter()
            .flat_map(|line| line.split_whitespace())
            .collect::<Vec<_>>()
            .join(" ")
    };
    (text, end)
}
