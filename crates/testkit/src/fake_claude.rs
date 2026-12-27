use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE: &str = include_str!("fake_claude/main.rs");

pub fn build_fake_claude(folder: &Path) -> PathBuf {
    let source = folder.join("fake_claude.rs");
    let executable = folder.join("claude.exe");
    if let Err(error) = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&source, SOURCE)) {
        panic!("fake claude source: {error}");
    }
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let built = Command::new(compiler)
        .args(["--edition", "2024", "--crate-name", "fake_claude", "-o"])
        .arg(&executable)
        .arg(&source)
        .output();
    match built {
        Ok(output) if output.status.success() => executable,
        Ok(output) => panic!("fake claude: {}", String::from_utf8_lossy(&output.stderr)),
        Err(error) => panic!("rustc: {error}"),
    }
}
