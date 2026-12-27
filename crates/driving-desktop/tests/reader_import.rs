#![cfg(test)]

mod support;

use std::fs::File;

use driving_desktop::reader::import::{Outcome, import};
use reading::{Drm, EpubError, EpubInfo, MAX_BOOK_BYTES};
use support::World;

#[test]
fn each_file_of_a_batch_gets_its_own_result() {
    let world = World::new();
    let ml = world.spaces.study("ML");
    let folder = tempfile::tempdir().expect("tempdir");
    let file = |name: &str, content: &[u8]| {
        let path = folder.path().join(name);
        std::fs::write(&path, content).expect("write");
        path
    };
    world.inspector.knows(b"bom", Ok(EpubInfo::default()));
    world.inspector.knows(b"com drm", Err(EpubError::Drm(Drm::AdobeAdept)));
    world.inspector.knows(b"quebrado", Err(EpubError::Corrupt));
    let huge = folder.path().join("enorme.epub");
    File::create(&huge)
        .and_then(|file| file.set_len(MAX_BOOK_BYTES as u64 + 1))
        .expect("sparse file");
    let paths = [
        file("bom.epub", b"bom"),
        file("igual.epub", b"bom"),
        file("drm.epub", b"com drm"),
        file("quebrado.epub", b"quebrado"),
        file("texto.epub", b"texto solto"),
        huge,
        folder.path().join("sumiu.epub"),
    ];
    let results: Vec<_> = paths
        .iter()
        .map(|path| import(&world.library.reading(), ml, path))
        .collect();
    let names: Vec<_> = results.iter().map(|one| one.file.as_str()).collect();
    assert_eq!(names[0], "bom.epub");
    let codes: Vec<_> = results
        .iter()
        .map(|one| match &one.outcome {
            Outcome::Added => "added",
            Outcome::Repeated => "repeated",
            Outcome::Refused { code, .. } => code,
        })
        .collect();
    assert_eq!(
        codes,
        [
            "added",
            "repeated",
            "drm",
            "corrupt",
            "not_epub",
            "too_large",
            "unreadable"
        ]
    );
    let messages: Vec<_> = results.iter().map(|one| one.message()).collect();
    assert!(messages[2].contains("DRM (Adobe ADEPT)"), "{}", messages[2]);
    assert!(messages[3].contains("corrompido"));
    assert!(messages[4].contains("não é um EPUB"));
    assert!(messages[5].contains("200 MiB"));
    assert!(messages[1].contains("já estava"));
    assert_eq!(world.library.reading().shelf(ml).expect("shelf").len(), 1);
}
