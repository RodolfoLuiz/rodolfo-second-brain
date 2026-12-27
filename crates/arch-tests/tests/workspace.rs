use std::path::{Path, PathBuf};
use std::{fs, io};

use arch_tests::{Dependency, Kind, read_workspace, violations};

fn workspace_manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml")
}

fn write(root: &Path, file: &str, content: &str) -> io::Result<()> {
    let path = root.join(file);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)
}

fn member(root: &Path, name: &str, dependencies: &str) -> io::Result<()> {
    let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{dependencies}");
    write(root, &format!("crates/{name}/Cargo.toml"), &manifest)?;
    write(root, &format!("crates/{name}/src/lib.rs"), "")
}

#[test]
fn real_workspace_has_no_violations() {
    let packages = read_workspace(&workspace_manifest()).expect("cargo metadata");
    assert!(packages.iter().any(|package| package.name == "kernel"));
    assert_eq!(violations(&packages), Vec::new());
}

#[test]
fn reads_renamed_build_dev_and_target_dependencies() -> io::Result<()> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("renamed-build-dev-target");
    write(
        &root,
        "Cargo.toml",
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n",
    )?;
    member(&root, "kernel", "")?;
    member(
        &root,
        "notes",
        "[dependencies]\ncore = { package = \"kernel\", path = \"../kernel\" }\n\
         [dev-dependencies]\nproptest = \"1\"\n\
         [build-dependencies]\nkernel = { path = \"../kernel\" }\n\
         [target.'cfg(unix)'.dependencies]\nrenamed = { package = \"libc\", version = \"0.2\" }\n",
    )?;

    let packages = read_workspace(&root.join("Cargo.toml")).expect("cargo metadata");

    let notes = packages
        .iter()
        .find(|package| package.name == "notes")
        .expect("notes package");
    let mut found = notes.dependencies.clone();
    found.sort_by_key(|dependency| (dependency.name.clone(), dependency.kind as u8));
    let dependency = |name: &str, kind, internal| Dependency {
        name: name.to_owned(),
        kind,
        internal,
    };
    assert_eq!(
        found,
        vec![
            dependency("kernel", Kind::Normal, true),
            dependency("kernel", Kind::Build, true),
            dependency("libc", Kind::Normal, false),
            dependency("proptest", Kind::Dev, false),
        ]
    );
    Ok(())
}

#[test]
fn the_mcp_server_names_nothing_that_approves_drafts_or_creates_cards() -> io::Result<()> {
    const FORBIDDEN: [&str; 7] = [
        "Database",
        "DraftRepository",
        "CardRepository",
        "DraftInbox",
        "Drafting",
        "DraftingPorts",
        "CardPorts",
    ];
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../driving-mcp/src");
    let mut read = 0;
    for entry in fs::read_dir(sources)? {
        let path = entry?.path();
        let text = fs::read_to_string(&path)?;
        let mut names = text.split(|c: char| !c.is_alphanumeric() && c != '_');
        let found = names.find(|name| FORBIDDEN.contains(name));
        assert_eq!(found, None, "{}", path.display());
        assert!(!text.contains("cards::Cards"), "{}", path.display());
        read += 1;
    }
    assert!(read > 1);
    Ok(())
}

#[test]
fn unsafe_code_is_allowed_in_a_single_place() -> io::Result<()> {
    let mut pending = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("..")];
    let mut allowed = Vec::new();
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let marker = ["allow", "(unsafe_code)"].concat();
                for _ in fs::read_to_string(&path)?.matches(&marker) {
                    allowed.push(path.file_name().unwrap_or_default().to_owned());
                }
            }
        }
    }
    assert_eq!(allowed, ["extension.rs"]);
    Ok(())
}
