use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

// Real repositories, built apart from the machine's own git configuration.
pub fn git(root: &Path, folder: &Path, arguments: &[&str]) {
    let settings = root.join("gitconfig");
    if !settings.exists() {
        fs::write(
            &settings,
            "[user]\n\tname = Pessoa Ficticia\n\temail = ficticia@example.org\n",
        )
        .expect("config");
    }
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    let status = command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", settings)
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "protocol.file.allow=always",
            "-C",
        ])
        .arg(folder)
        .args(arguments)
        .output()
        .expect("git");
    assert!(
        status.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&status.stderr)
    );
}

pub type Tree = BTreeMap<PathBuf, (Option<Vec<u8>>, SystemTime)>;

// Every name, content and modification time under `root`, `.git` included.
pub fn tree(root: &Path) -> Tree {
    let mut found = Tree::new();
    let mut pending = vec![root.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).expect("folder") {
            let path = entry.expect("entry").path();
            let about = fs::symlink_metadata(&path).expect("metadata");
            let content = if about.is_dir() {
                pending.push(path.clone());
                None
            } else {
                Some(fs::read(&path).expect("content"))
            };
            found.insert(path, (content, about.modified().expect("modified")));
        }
    }
    found
}

pub struct Repositories {
    pub root: tempfile::TempDir,
    pub main: PathBuf,
    pub worktree: PathBuf,
    pub submodule: PathBuf,
    pub separate: PathBuf,
}

pub fn repositories() -> Repositories {
    let root = tempfile::tempdir().expect("tempdir");
    let at = |name: &str| root.path().join(name);
    let (main, library, separate) = (at("principal"), at("biblioteca"), at("separado"));
    for folder in [&main, &library] {
        fs::create_dir_all(folder.join("src").join("fundo")).expect("folders");
        fs::write(folder.join("src").join("fundo").join("nota.txt"), "sintetico").expect("file");
        git(root.path(), folder, &["init"]);
        git(root.path(), folder, &["add", "."]);
        git(root.path(), folder, &["commit", "-m", "inicio"]);
    }
    let worktree = at("arvore-extra");
    git(
        root.path(),
        &main,
        &["worktree", "add", &worktree.display().to_string(), "-b", "extra"],
    );
    let library_url = library.display().to_string();
    git(root.path(), &main, &["submodule", "add", &library_url, "modulo"]);
    git(root.path(), &main, &["commit", "-m", "modulo"]);
    let store = at("guardado.git");
    git(
        root.path(),
        root.path(),
        &[
            "init",
            &format!("--separate-git-dir={}", store.display()),
            &separate.display().to_string(),
        ],
    );
    Repositories {
        submodule: main.join("modulo"),
        main,
        worktree,
        separate,
        root,
    }
}
