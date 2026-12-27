#![cfg(test)]

use std::str::FromStr;

use driving_desktop::frame::serve;
use kernel::Sha256;
use notes::ImageType;

const HOST: &str = "http://dioxus.index.html";

#[test]
fn page_and_bundle_come_from_the_binary_under_a_strict_policy() {
    let page = serve("/frame.html", "n0nce", HOST, |_| None);
    assert_eq!(page.status, 200);
    for rule in [
        "default-src 'none'",
        "script-src 'self';",
        "connect-src 'none'",
        "'nonce-n0nce'",
        "frame-ancestors http://dioxus.index.html",
    ] {
        assert!(page.csp.contains(rule), "{rule}");
    }
    assert!(!page.csp.contains("unsafe-eval"));
    let html = String::from_utf8(page.body).expect("utf-8");
    assert!(!html.contains("<script>"), "inline script");
    for asset in ["/editor.js", "/editor.css", "/frame.css", "/boot.js"] {
        assert!(html.contains(asset));
        assert_eq!(serve(asset, "n", HOST, |_| None).status, 200, "{asset}");
    }
}

#[test]
fn images_are_served_only_when_the_open_note_owns_them() {
    let owned = Sha256::from_bytes([7; 32]);
    let lookup = |hash| (hash == owned).then(|| (ImageType::Png, vec![1, 2, 3]));
    let served = serve(&format!("/anexo/{owned}"), "n", HOST, lookup);
    assert_eq!(
        (served.status, served.content_type, served.body),
        (200, "image/png", vec![1, 2, 3])
    );
    let other = Sha256::from_bytes([8; 32]);
    assert_eq!(serve(&format!("/anexo/{other}"), "n", HOST, lookup).status, 404);
}

#[test]
fn unknown_and_traversing_paths_are_not_found() {
    for path in [
        "/",
        "/frame.htm",
        "/../Cargo.toml",
        "/anexo/..",
        "/anexo/zz",
        "/editor.js/x",
    ] {
        let hit = |_| Some((ImageType::Png, vec![0]));
        assert_eq!(serve(path, "n", HOST, hit).status, 404, "{path}");
    }
    assert!(Sha256::from_str("zz").is_err());
}
