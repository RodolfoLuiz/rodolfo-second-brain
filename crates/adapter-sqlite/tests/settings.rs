use adapter_sqlite::{Database, SqliteSettings};
use kernel::SettingStore;

#[test]
fn setting_is_kept_across_reopenings_and_overwritten_by_key() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder.path().join("brain.db");
    let settings = SqliteSettings::new(Database::open(&path).expect("open"));
    assert_eq!(settings.get("editor.text_size"), Ok(None));
    settings.set("editor.text_size", "large").expect("set");
    settings.set("editor.text_size", "small").expect("overwrite");
    drop(settings);
    let reopened = SqliteSettings::new(Database::open(&path).expect("reopen"));
    assert_eq!(reopened.get("editor.text_size"), Ok(Some("small".to_owned())));
    assert_eq!(reopened.get("window.size"), Ok(None));
}
