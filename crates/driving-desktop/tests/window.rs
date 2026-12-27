#![cfg(test)]

use driving_desktop::reader::serve::{Guards, guards};
use driving_desktop::window::browser_args;

#[test]
fn debugging_port_exists_only_when_asked_in_a_debug_build() {
    for (asked, debug) in [(false, false), (false, true), (true, false)] {
        assert!(!browser_args(asked, debug, Guards::default()).contains("remote-debugging"));
    }
    assert!(browser_args(true, true, Guards::default()).contains("--remote-debugging-port=0"));
    assert!(browser_args(false, false, Guards::default()).contains("--host-resolver-rules"));
}

#[test]
fn the_host_rule_leaves_only_when_a_debug_test_asks() {
    let kept = browser_args(false, false, guards(Some("hosts"), false));
    assert!(kept.contains("MAP * ~NOTFOUND , EXCLUDE 127.0.0.1"));
    assert!(!browser_args(false, true, guards(Some("hosts"), true)).contains("--host-resolver-rules"));
}
