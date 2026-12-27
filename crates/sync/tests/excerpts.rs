#![cfg(test)]

use std::collections::HashSet;

use kernel::Sha256;
use sync::{Chunk, EXCERPT_LIMIT_CHARS, EXCERPT_MIN_CHARS, EXCERPT_TARGET_CHARS, MAX_BLOCK_CHARS, find_excerpt, split};

fn paragraph(tag: &str, length: usize) -> String {
    let mut text = format!("{tag}:");
    while text.chars().count() < length {
        text.push_str(" palavra");
    }
    text
}

fn fresh(markdown: &str) -> Vec<Chunk> {
    split(markdown, &HashSet::new()).chunks
}

fn known(chunks: &[Chunk]) -> HashSet<Sha256> {
    chunks.iter().map(|chunk| chunk.hash).collect()
}

fn changed(before: &str, after: &str) -> Vec<Chunk> {
    let done = known(&fresh(before));
    let now = split(after, &done).chunks;
    now.into_iter().filter(|chunk| !done.contains(&chunk.hash)).collect()
}

fn long_note(count: usize, length: usize) -> Vec<String> {
    (0..count).map(|n| paragraph(&format!("p{n}"), length)).collect()
}

#[test]
fn a_long_section_is_packed_up_to_the_target_without_losing_text() {
    let paragraphs = long_note(20, 500);
    let chunks = fresh(&paragraphs.join("\n\n"));

    assert!(chunks.len() > 1);
    for chunk in &chunks {
        let length = chunk.body.chars().count();
        assert!(length <= EXCERPT_LIMIT_CHARS, "{length}");
        assert!(length >= EXCERPT_MIN_CHARS, "{length}");
    }
    let joined: Vec<&str> = chunks.iter().map(|chunk| chunk.body.as_str()).collect();
    assert_eq!(joined.join("\n\n"), paragraphs.join("\n\n"));
    const { assert!(EXCERPT_MIN_CHARS < EXCERPT_TARGET_CHARS && EXCERPT_TARGET_CHARS < EXCERPT_LIMIT_CHARS) };
}

#[test]
fn changing_growing_inserting_or_removing_one_paragraph_touches_one_excerpt() {
    let paragraphs = long_note(20, 500);
    let before = paragraphs.join("\n\n");
    for target in 0..paragraphs.len() {
        for edit in ["curto".to_owned(), paragraph("maior", 1_000)] {
            let mut after = paragraphs.clone();
            after[target] = edit.clone();
            let redone = changed(&before, &after.join("\n\n"));
            assert_eq!(redone.len(), 1, "{target}");
            assert!(redone[0].body.contains(&edit), "{target}");
        }
        let mut inserted = paragraphs.clone();
        inserted.insert(target, "um parágrafo novo".to_owned());
        assert_eq!(changed(&before, &inserted.join("\n\n")).len(), 1, "{target}");
        let mut removed = paragraphs.clone();
        removed.remove(target);
        assert!(changed(&before, &removed.join("\n\n")).len() <= 1, "{target}");
    }
    let appended = format!("{before}\n\n{}", paragraph("fim", 200));
    let redone = changed(&before, &appended);
    assert_eq!(redone.len(), 1);
    assert!(redone[0].body.starts_with("fim:"));
}

#[test]
fn headings_bound_the_excerpts_and_travel_with_them() {
    let note = "# Título\n\ntexto um\n\n## Sub\n\ntexto dois\n\n# Outro\n\ntexto três\n";
    let chunks = fresh(note);
    let found: Vec<(&[String], &str)> = chunks
        .iter()
        .map(|chunk| (chunk.headings.as_slice(), chunk.body.as_str()))
        .collect();
    let path = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        found,
        [
            (path(&["Título"]).as_slice(), "texto um"),
            (path(&["Título", "Sub"]).as_slice(), "texto dois"),
            (path(&["Outro"]).as_slice(), "texto três"),
        ]
    );
    let renamed = note.replace("## Sub", "## Renomeado");
    assert_eq!(changed(note, &renamed), []);
}

#[test]
fn formulas_code_tables_lists_and_quotes_are_never_cut() {
    let row = paragraph("célula", 100);
    let table: String = (0..40).map(|n| format!("| {n} | {row} |\n")).collect();
    let code = format!(
        "```rust\n{}\n\n# não é título\n\n{}\n```",
        paragraph("a", 1_500),
        paragraph("b", 1_500)
    );
    let math = format!("$$\n{}\n\n{}\n$$", paragraph("x", 1_500), paragraph("y", 1_500));
    let list: String = (0..30)
        .map(|n| format!("- {n} {row}\n\n  continuação {n}\n\n"))
        .collect();
    let quote: String = (0..40).map(|n| format!("> {n} {row}\n")).collect();
    for block in [table, code, math, list, quote] {
        let block = block.trim_end();
        let chunks = fresh(&format!("antes\n\n{block}\n\ndepois"));
        let holding = chunks.iter().filter(|chunk| chunk.body.contains(block)).count();
        assert_eq!(holding, 1, "{}", &block[..20]);
    }
}

#[test]
fn layout_that_changes_no_content_changes_no_hash() {
    let note = "Primeira linha\nsegunda linha.\n\n- um\n- dois\n";
    let same = "Primeira   linha segunda\r\nlinha.   \r\n\r\n\r\n\r\n- um  \r\n- dois\r\n\r\n";
    assert_eq!(known(&fresh(note)), known(&fresh(same)));
    let code = "```\na  b\n```";
    assert_ne!(known(&fresh(code)), known(&fresh("```\na b\n```")));
}

#[test]
fn the_hash_is_versioned_and_fixed() {
    let chunks = fresh("conteúdo fixo");
    assert_eq!(
        chunks[0].hash.to_string(),
        "f0757719b5a5f830eda0ada5cf971da54acccdd5a75198c3fcd409a8e1bb5e3b"
    );
}

#[test]
fn a_block_beyond_the_ceiling_is_left_out_and_counted() {
    let huge = paragraph("enorme", MAX_BLOCK_CHARS + 10);
    let found = split(&format!("antes\n\n{huge}\n\ndepois"), &HashSet::new());
    assert_eq!(found.oversize, 1);
    assert!(found.chunks.iter().all(|chunk| !chunk.body.contains("enorme")));
    assert_eq!(found.chunks.len(), 2);
}

#[test]
fn an_excerpt_is_found_again_only_while_its_text_is_unchanged() {
    let paragraphs = long_note(10, 500);
    let note = paragraphs.join("\n\n");
    let chunk = fresh(&note).remove(1);
    let moved = format!("novo começo\n\n{note}");
    assert_eq!(
        find_excerpt(&moved, chunk.hash).map(|found| found.body),
        Some(chunk.body.clone())
    );
    let edited = note.replace("p4:", "p4 alterado:");
    let gone = fresh(&note)
        .into_iter()
        .find(|chunk| chunk.body.contains("p4:"))
        .expect("p4");
    assert_eq!(find_excerpt(&edited, gone.hash), None);
    assert_eq!(find_excerpt("", chunk.hash), None);
}

#[test]
fn a_formula_mark_that_never_closes_does_not_swallow_the_note() {
    let markdown = "No shell, $$ é o número do processo.\n\n# Outra\n\ntexto da outra seção";

    let chunks = split(markdown, &std::collections::HashSet::new()).chunks;

    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[1].headings, ["Outra"]);
    assert_eq!(chunks[1].body, "texto da outra seção");
}
