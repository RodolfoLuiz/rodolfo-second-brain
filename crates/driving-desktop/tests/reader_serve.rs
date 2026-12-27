#![cfg(test)]

mod support;

use driving_desktop::reader::serve::{Access, Guards, guards, serve};
use kernel::{Sha256, SpaceId};
use support::{PNG, World};

const HOST: &str = "http://dioxus.index.html";

fn get(world: &World, path: &str, access: Access) -> (u16, Vec<u8>) {
    let served = serve(path, Guards::default(), HOST, access, &world.library.reading());
    (served.status, served.body)
}

fn open(space: SpaceId, book: Sha256) -> Access {
    Access {
        library: Some(space),
        book: Some(book),
    }
}

#[test]
fn the_book_is_served_only_while_open_in_a_study_that_holds_it() {
    let world = World::new();
    let ml = world.spaces.study("ML");
    let other = world.spaces.study("Estatística");
    let book = world.add(ml, b"um livro").book.sha256;
    let second = world.add(other, b"outro livro").book.sha256;
    let path = format!("/livro/{book}");

    assert_eq!(get(&world, &path, open(ml, book)), (200, b"um livro".to_vec()));
    assert_eq!(get(&world, &path, Access::default()).0, 404);
    assert_eq!(get(&world, &path, open(ml, second)).0, 404);
    assert_eq!(get(&world, &path, open(other, book)).0, 404);
    assert_eq!(get(&world, &format!("/livro/{second}"), open(ml, second)).0, 404);
    assert_eq!(get(&world, "/livro/../brain.db", open(ml, book)).0, 404);
}

#[test]
fn a_cover_is_served_only_for_a_book_of_the_study_on_screen() {
    let world = World::new();
    let ml = world.spaces.study("ML");
    let other = world.spaces.study("Estatística");
    let book = world.add(ml, b"um livro").book.sha256;
    let on = |space| Access {
        library: Some(space),
        book: None,
    };
    assert_eq!(get(&world, &format!("/capa/{book}"), on(ml)), (200, PNG.to_vec()));
    assert_eq!(get(&world, &format!("/capa/{book}"), on(other)).0, 404);
    assert_eq!(get(&world, &format!("/capa/{book}"), Access::default()).0, 404);
}

#[test]
fn every_answer_of_the_reader_origin_carries_the_strict_policy() {
    let world = World::new();
    for path in ["/leitor.html", "/leitor.js", "/leitor.css", "/nada"] {
        let served = serve(
            path,
            Guards::default(),
            HOST,
            Access::default(),
            &world.library.reading(),
        );
        let csp = served.csp.expect("policy");
        for directive in [
            "default-src 'none'",
            "script-src http://livro.localhost/leitor.js",
            "connect-src http://livro.localhost/livro/",
            "img-src blob: data:",
            "frame-src blob:",
            "object-src 'none'",
            "base-uri 'none'",
            "form-action 'none'",
            "frame-ancestors http://dioxus.index.html",
        ] {
            assert!(csp.contains(directive), "{path}: {directive} in {csp}");
        }
        assert!(!csp.contains("unsafe-eval") && !csp.contains("http:;"), "{csp}");
    }
}

#[test]
fn layers_are_only_weakened_in_a_debug_build() {
    assert_eq!(guards(Some("csp,sandbox,sanitize,hosts"), false), Guards::default());
    assert_eq!(guards(None, true), Guards::default());
    let all = guards(Some("csp,sandbox,sanitize,hosts"), true);
    assert!(!all.csp && !all.sandbox && !all.sanitize && !all.hosts);
    let only = guards(Some("sandbox"), true);
    assert!(only.csp && !only.sandbox && only.sanitize && only.hosts);
}
