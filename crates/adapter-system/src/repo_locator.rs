use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use projects::{Location, RepoLocator};

// The pointer files and configurations read here are small; anything longer is not one.
const MAX_BYTES: u64 = 64 * 1024;

// Reads the layout of git itself, without running it: `git` may rewrite the index while reading.
#[derive(Debug, Clone, Copy, Default)]
pub struct FolderRepos;

impl RepoLocator for FolderRepos {
    fn exists(&self, folder: &Path) -> bool {
        folder.is_dir()
    }

    fn canonical(&self, folder: &Path) -> Option<PathBuf> {
        fs::canonicalize(folder).ok()
    }

    fn locate(&self, folder: &Path) -> Option<Location> {
        let folder = fs::canonicalize(folder).ok()?;
        for root in folder.ancestors() {
            let dot = root.join(".git");
            if dot.is_file() {
                let common = pointed(root, &dot)?;
                return Some(Location {
                    root: root.to_owned(),
                    common,
                });
            }
            if dot.join("HEAD").is_file() {
                return Some(Location {
                    root: root.to_owned(),
                    common: fs::canonicalize(&dot).ok()?,
                });
            }
        }
        None
    }
}

fn text(file: &Path) -> Option<String> {
    let mut text = String::new();
    File::open(file).ok()?.take(MAX_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

// A `.git` file only counts when the repository it names agrees: any folder can hold one that points anywhere.
fn pointed(root: &Path, dot: &Path) -> Option<PathBuf> {
    let content = text(dot)?;
    let target = content.strip_prefix("gitdir:")?.trim();
    let git = fs::canonicalize(root.join(target)).ok()?;
    if !git.join("HEAD").is_file() {
        return None;
    }
    if let Some(common) = text(&git.join("commondir")) {
        let back = text(&git.join("gitdir"))?;
        let back = fs::canonicalize(git.join(back.trim())).ok()?;
        let common = fs::canonicalize(git.join(common.trim())).ok()?;
        let own = git.parent() == Some(common.join("worktrees").as_path());
        return (own && back == fs::canonicalize(dot).ok()?).then_some(common);
    }
    // The `.git` folder of another working tree is never borrowed.
    if git.file_name().is_some_and(|name| name == ".git") {
        return None;
    }
    match work_tree(&git) {
        Some(tree) => (fs::canonicalize(git.join(tree)).ok()? == root).then_some(git),
        None => Some(git),
    }
}

fn work_tree(git: &Path) -> Option<String> {
    let config = text(&git.join("config"))?;
    config.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        let value = value.trim().trim_matches('"');
        (key.trim() == "worktree").then(|| value.to_owned())
    })
}
