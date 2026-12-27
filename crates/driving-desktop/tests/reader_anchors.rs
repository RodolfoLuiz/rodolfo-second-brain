#![cfg(test)]

use driving_desktop::reader::anchors::{Lost, matches, relocate};
use reading::{Anchor, Mark};

fn anchor(quote: &str, before: &str, after: &str) -> Anchor {
    Anchor::new(
        "epubcfi(/6/2!/4/2,/1:0,/1:5)".parse().expect("cfi"),
        quote,
        before,
        after,
        "",
    )
}

#[test]
fn a_saved_position_holds_only_while_the_text_under_it_is_the_quote() {
    let mark = anchor("descida do  gradiente", "", "");
    assert!(matches(&mark, Mark::Underline, Some("descida do\ngradiente")));
    assert!(!matches(&mark, Mark::Underline, Some("descida do gradient")));
    assert!(!matches(&mark, Mark::Underline, None));
    assert!(matches(&anchor("", "", ""), Mark::Bookmark, Some("")));
    assert!(!matches(&anchor("", "", ""), Mark::Bookmark, None));
}

#[test]
fn a_moved_quote_is_found_in_utf16_offsets() {
    let sections = vec!["nada aqui".to_owned(), "😀 ação:\n o  trecho citado.".to_owned()];
    let found = relocate(&anchor("o trecho citado", "", ""), &sections).expect("found");
    let start = "😀 ação:\n ".encode_utf16().count();
    assert_eq!(found, (1, start, start + "o  trecho citado".encode_utf16().count()));
}

#[test]
fn an_absent_or_repeated_quote_is_never_guessed() {
    let sections = vec!["o mesmo trecho e o mesmo trecho".to_owned()];
    assert_eq!(
        relocate(&anchor("o mesmo trecho", "", ""), &sections),
        Err(Lost::Ambiguous)
    );
    assert_eq!(relocate(&anchor("outro texto", "", ""), &sections), Err(Lost::Missing));
}
