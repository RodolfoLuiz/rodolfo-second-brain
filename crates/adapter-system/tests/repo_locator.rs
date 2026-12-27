#![cfg(test)]

mod support;

use std::fs;
use std::path::Path;

use adapter_system::FolderRepos;
use projects::{Location, RepoLocator};

use support::{repositories, tree};

fn canonical(folder: &Path) -> std::path::PathBuf {
    fs::canonicalize(folder).expect("canonical")
}

fn located(folder: &Path) -> Location {
    FolderRepos.locate(folder).expect("a repository")
}

#[test]
fn raiz_subpasta_e_worktree_sao_o_mesmo_repositorio() {
    let repos = repositories();
    let before = tree(repos.root.path());

    let root = located(&repos.main);
    let deep = located(&repos.main.join("src").join("fundo"));
    let extra = located(&repos.worktree);
    let extra_deep = located(&repos.worktree.join("src").join("fundo"));

    assert_eq!(root.root, canonical(&repos.main));
    assert_eq!(root.common, canonical(&repos.main.join(".git")));
    assert_eq!(deep, root);
    assert_eq!(extra.root, canonical(&repos.worktree));
    assert_eq!(extra.common, root.common);
    assert_eq!(extra_deep, extra);
    assert_eq!(tree(repos.root.path()), before);
}

#[test]
fn submodulo_e_git_separado_sao_repositorios_proprios() {
    let repos = repositories();
    let before = tree(repos.root.path());

    let submodule = located(&repos.submodule.join("src"));
    let separate = located(&repos.separate);

    assert_eq!(submodule.root, canonical(&repos.submodule));
    assert_eq!(
        submodule.common,
        canonical(&repos.main.join(".git").join("modules").join("modulo"))
    );
    assert_eq!(separate.common, canonical(&repos.root.path().join("guardado.git")));
    assert_eq!(tree(repos.root.path()), before);
}

#[test]
fn um_arquivo_git_nao_se_faz_passar_por_outro_repositorio() {
    let repos = repositories();
    let main = repos.main.join(".git");
    let pointers = [
        main.clone(),
        main.join("worktrees").join("arvore-extra"),
        main.join("modules").join("modulo"),
        repos.root.path().join("nao-existe"),
    ];
    for (index, pointer) in pointers.iter().enumerate() {
        let forged = repos.root.path().join(format!("forjado-{index}"));
        fs::create_dir(&forged).expect("folder");
        fs::write(forged.join(".git"), format!("gitdir: {}\n", pointer.display())).expect("pointer");
        assert_eq!(FolderRepos.locate(&forged), None, "{}", pointer.display());
    }
    let garbage = repos.root.path().join("quebrado");
    fs::create_dir(&garbage).expect("folder");
    fs::write(garbage.join(".git"), "nada").expect("pointer");
    assert_eq!(FolderRepos.locate(&garbage), None);
}

#[test]
fn pasta_comum_ou_ausente_nao_e_repositorio() {
    let folder = tempfile::tempdir().expect("tempdir");
    let plain = folder.path().join("Anotacoes");
    fs::create_dir(&plain).expect("folder");
    let missing = folder.path().join("sumiu");

    assert!(FolderRepos.exists(&plain));
    assert!(!FolderRepos.exists(&missing));
    assert_eq!(FolderRepos.canonical(&missing), None);
    let shouting = folder.path().join("ANOTACOES");
    assert_eq!(FolderRepos.canonical(&shouting), Some(canonical(&plain)));
    assert_eq!(FolderRepos.locate(&plain), None);
    assert_eq!(FolderRepos.locate(&missing), None);
}
