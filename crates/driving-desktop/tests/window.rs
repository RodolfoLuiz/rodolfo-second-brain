#![cfg(test)]

use driving_desktop::window::browser_args;

#[test]
fn debugging_port_exists_only_when_asked_in_a_debug_build() {
    for (asked, debug) in [(false, false), (false, true), (true, false)] {
        assert!(!browser_args(asked, debug).contains("remote-debugging"));
    }
    assert!(browser_args(true, true).contains("--remote-debugging-port=0"));
    assert!(browser_args(false, false).contains("--host-resolver-rules"));
}
