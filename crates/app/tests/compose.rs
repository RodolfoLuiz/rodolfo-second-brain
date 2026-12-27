#![cfg(test)]

use std::ffi::OsString;
use std::path::PathBuf;

use app::{Layout, home_folder, webview_overrides};

fn env(name: &str) -> Option<OsString> {
    match name {
        "LOCALAPPDATA" => Some(r"C:\Users\x\AppData\Local".into()),
        "RODOLFO_SECOND_BRAIN_HOME" => Some(r"D:\outra".into()),
        _ => None,
    }
}

fn arguments(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

#[test]
fn folder_comes_from_the_argument_then_the_variable_then_local_app_data() {
    assert_eq!(
        home_folder(arguments(&["--home", r"D:\a"]), env),
        Some(PathBuf::from(r"D:\a"))
    );
    assert_eq!(home_folder(arguments(&[]), env), Some(PathBuf::from(r"D:\outra")));
    let plain = |name: &str| env(name).filter(|_| name == "LOCALAPPDATA");
    let default = PathBuf::from(r"C:\Users\x\AppData\Local\rodolfo-second-brain");
    assert_eq!(home_folder(arguments(&[]), plain), Some(default.clone()));
    let layout = Layout::new(default.clone());
    assert_eq!(layout.data.database(), default.join("data").join("brain.db"));
    assert_eq!(layout.data.blobs(), default.join("data").join("blobs"));
}

#[test]
fn a_home_argument_without_a_folder_never_falls_back_to_the_real_one() {
    assert_eq!(home_folder(arguments(&["--home"]), env), None);
    assert_eq!(home_folder(arguments(&["--home", ""]), env), None);
}

#[test]
fn every_webview2_override_left_in_the_environment_is_dropped() {
    let names = arguments(&[
        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
        "webview2_pipe_for_script_debugger",
        "WebView2_Browser_Executable_Folder",
        "LOCALAPPDATA",
        "WEBVIEW",
    ]);
    assert_eq!(webview_overrides(names.clone()), names[..3].to_vec());
}
