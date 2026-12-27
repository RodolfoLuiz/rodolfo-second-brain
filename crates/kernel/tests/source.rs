#![cfg(test)]

use kernel::{Cfi, ClassId, NoteId, RepoId, Sha256, SourceError, SourceRef};

const V7: &str = "0190b8a4-7c2e-7f31-9a4b-2d6e8f1c5a70";
const HASH: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
const CFI: &str = "epubcfi(/6/4[cap#1]!/4/2,/1:0,/1:5)";

fn every_kind() -> Vec<SourceRef> {
    let note: NoteId = V7.parse().expect("note id");
    let class: ClassId = V7.parse().expect("class id");
    let repo: RepoId = V7.parse().expect("repo id");
    let book: Sha256 = HASH.parse().expect("hash");
    let cfi: Cfi = CFI.parse().expect("cfi");
    vec![
        SourceRef::note(note),
        SourceRef::epub_excerpt(book, cfi),
        SourceRef::class(class),
        SourceRef::repository(repo, None).expect("repository"),
        SourceRef::repository(repo, Some("docs/a b#c.md".to_owned())).expect("repository file"),
    ]
}

#[test]
fn ida_e_volta_de_texto_das_origens() {
    let texts: Vec<String> = every_kind().iter().map(ToString::to_string).collect();

    assert_eq!(
        texts,
        [
            format!("note:{V7}"),
            format!("epub:{HASH}#{CFI}"),
            format!("class:{V7}"),
            format!("repo:{V7}"),
            format!("repo:{V7}/docs/a b#c.md"),
        ]
    );
    for (text, source) in texts.iter().zip(every_kind()) {
        assert_eq!(text.parse(), Ok(source));
    }
}

#[test]
fn recusa_origem_invalida() {
    let cases = [
        String::new(),
        V7.to_owned(),
        format!("card:{V7}"),
        "note:abc".to_owned(),
        "note:550e8400-e29b-41d4-a716-446655440000".to_owned(),
        format!("epub:{HASH}"),
        format!("epub:abc#{CFI}"),
        format!("epub:{HASH}#"),
        format!("epub:{HASH}#/6/4"),
        format!("repo:{V7}/"),
        format!("repo:{V7}x"),
    ];
    for text in cases {
        assert_eq!(text.parse::<SourceRef>(), Err(SourceError), "{text}");
    }
    let repo: RepoId = V7.parse().expect("repo id");
    assert_eq!(SourceRef::repository(repo, Some(String::new())), Err(SourceError));
}

#[test]
fn hash_aceita_so_64_digitos_hexadecimais() {
    let hash: Sha256 = HASH.to_uppercase().parse().expect("hash");

    assert_eq!(hash.to_string(), HASH);
    assert_eq!(Sha256::from_bytes(*hash.as_bytes()), hash);
    for text in [
        &HASH[..63],
        &format!("{HASH}0"),
        &format!("+{}", &HASH[1..]),
        &"é".repeat(32),
    ] {
        assert_eq!(text.parse::<Sha256>(), Err(SourceError), "{text}");
    }
}
