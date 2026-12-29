#![allow(dead_code)]

use std::sync::Arc;

use driving_desktop::library::Library;
use reading::{Anchor, EpubInfo, ShelfBook, Text};
use testkit::{FakeClasses, FakeClock, FakeInspector, FakeSpaces, InMemoryBlobs, InMemoryBooks, SequentialIds};
use time::macros::{datetime, offset};

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\ncapa";

pub struct World {
    pub spaces: Arc<FakeSpaces>,
    pub inspector: Arc<FakeInspector>,
    pub library: Library,
}

impl World {
    pub fn new() -> Self {
        let spaces = Arc::new(FakeSpaces::default());
        let inspector = Arc::new(FakeInspector::default());
        let library = Library {
            books: Arc::new(InMemoryBooks::default()),
            studies: spaces.clone(),
            classes: Arc::new(FakeClasses::default()),
            inspector: inspector.clone(),
            blobs: Arc::new(InMemoryBlobs::default()),
            clock: Arc::new(FakeClock::new(datetime!(2026-12-26 12:00 UTC), offset!(-3))),
            ids: Arc::new(SequentialIds::default()),
        };
        Self {
            spaces,
            inspector,
            library,
        }
    }

    pub fn add(&self, space: kernel::SpaceId, content: &[u8]) -> ShelfBook {
        let info = EpubInfo {
            title: Some(Text::new("Livro")),
            cover: Some(reading::CoverImage {
                kind: reading::CoverType::Png,
                bytes: PNG.to_vec(),
            }),
            ..EpubInfo::default()
        };
        self.inspector.knows(content, Ok(info));
        self.library.reading().add(space, "livro.epub", content).expect("book")
    }
}

pub fn anchor(quote: &str) -> Anchor {
    Anchor::new(
        "epubcfi(/6/2!/4/2,/1:0,/1:5)".parse().expect("cfi"),
        quote,
        "",
        "",
        "Capítulo",
    )
}
