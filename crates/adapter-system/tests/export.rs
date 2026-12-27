#![cfg(test)]

use std::fs;
use std::path::Path;

use adapter_system::FolderTarget;
use notes::{Entry, ExportTarget, TargetError};

fn folder() -> (tempfile::TempDir, FolderTarget) {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = FolderTarget::new(dir.path().join("saida"));
    (dir, target)
}

fn entries(path: &Path) -> Vec<String> {
    let found = fs::read_dir(path).expect("read");
    let mut names: Vec<String> = found
        .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn grava_com_subpasta_e_nao_sobrescreve_sem_permissao() {
    let (dir, target) = folder();
    assert_eq!(target.probe("imagens/a.png"), Ok(Entry::Absent));

    target.write("imagens/a.png", b"um", false).expect("write");

    assert_eq!(target.probe("IMAGENS/A.PNG"), Ok(Entry::File));
    let refused = target.write("imagens/A.png", b"dois", false);
    assert_eq!(refused, Err(TargetError::AlreadyExists));
    let file = dir.path().join("saida/imagens/a.png");
    assert_eq!(fs::read(&file).expect("read"), b"um");
    target.write("imagens/a.png", b"dois", true).expect("replace");
    assert_eq!(fs::read(&file).expect("read"), b"dois");
    assert_eq!(entries(&dir.path().join("saida/imagens")), ["a.png"]);
}

#[test]
fn pasta_no_lugar_de_arquivo_e_arquivo_no_lugar_de_pasta_sao_bloqueios() {
    let (dir, target) = folder();
    fs::create_dir_all(dir.path().join("saida/n.md")).expect("dir");
    fs::write(dir.path().join("saida/imagens"), b"").expect("file");

    assert_eq!(target.probe("n.md"), Ok(Entry::Blocked));
    assert_eq!(target.probe("imagens/a.png"), Ok(Entry::Blocked));
}

#[test]
fn nenhum_caminho_sai_da_pasta_escolhida() {
    let (dir, target) = folder();
    let outside = [
        "../fora.md",
        "a/../../fora.md",
        "..\\fora.md",
        "/fora.md",
        "C:/fora.md",
        "C:fora.md",
        "a//b",
        ".",
        "",
    ];

    for path in outside {
        assert_eq!(
            target.write(path, b"x", true),
            Err(TargetError::InvalidPath),
            "{path:?}"
        );
        assert_eq!(target.probe(path), Err(TargetError::InvalidPath), "{path:?}");
    }
    assert_eq!(entries(dir.path()), Vec::<String>::new());
}
