#![cfg(test)]

use std::fs;

use adapter_system::FileLog;

fn read_all(folder: &std::path::Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = fs::read_dir(folder)
        .expect("dir")
        .map(|entry| {
            let entry = entry.expect("entry");
            let text = fs::read_to_string(entry.path()).expect("text");
            (entry.file_name().to_string_lossy().into_owned(), text)
        })
        .collect();
    files.sort();
    files
}

#[test]
fn lines_are_stamped_and_appended() {
    let folder = tempfile::tempdir().expect("tempdir");
    let log = FileLog::new(folder.path().to_owned(), 1024, 3);
    log.line("note.save id=1 error=conflict");
    FileLog::new(folder.path().to_owned(), 1024, 3).line("app.start");
    let files = read_all(folder.path());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0, "app.log");
    let lines: Vec<&str> = files[0].1.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with(" note.save id=1 error=conflict"), "{}", lines[0]);
    assert!(lines[0].starts_with("20"), "{}", lines[0]);
}

#[test]
fn full_file_rotates_and_only_the_newest_ones_are_kept() {
    let folder = tempfile::tempdir().expect("tempdir");
    let log = FileLog::new(folder.path().to_owned(), 80, 3);
    for index in 0..10 {
        log.line(&format!("event.number.{index} padding padding padding"));
    }
    let files = read_all(folder.path());
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["app.1.log", "app.2.log", "app.log"]);
    assert!(files[2].1.contains("event.number.9"));
    assert!(files[0].1.contains("event.number.8"));
}
