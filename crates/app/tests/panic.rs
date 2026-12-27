#![cfg(test)]

use adapter_system::FileLog;
use app::log_panics_without_their_message;

#[test]
fn panic_reaches_the_log_without_its_message() {
    let folder = tempfile::tempdir().expect("tempdir");
    log_panics_without_their_message(FileLog::new(folder.path().to_owned(), 4096, 2));
    let outcome = std::thread::spawn(|| panic!("SENTINELA-DO-PANICO")).join();
    assert!(outcome.is_err());
    let log = std::fs::read_to_string(folder.path().join("app.log")).expect("log");
    assert!(log.contains("app.panic panic.rs:"), "{log}");
    assert!(!log.contains("SENTINELA"), "{log}");
}
