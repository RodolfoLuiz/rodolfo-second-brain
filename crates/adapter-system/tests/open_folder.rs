#![cfg(test)]

use std::fs;

use adapter_system::folder_command;

#[test]
fn abre_a_pasta_no_explorer_e_nada_dentro_ou_ao_lado_dela() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("meu código, parte 2");
    fs::create_dir(&folder).expect("folder");
    fs::write(dir.path().join("meu código, parte 2.bat"), "").expect("neighbour");

    let command = folder_command(&folder).expect("command");

    let program = std::path::Path::new(command.get_program());
    assert!(program.is_absolute(), "{}", program.display());
    assert!(program.ends_with("explorer.exe"), "{}", program.display());
    // The trailing separator keeps the shell from completing the name with an extension.
    let expected = format!("\"{}\\\"", folder.display());
    let arguments: Vec<_> = command.get_args().collect();
    assert_eq!(arguments, [expected.as_str()]);
}

#[test]
fn o_que_nao_e_uma_pasta_nao_e_aberto() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("programa.bat");
    fs::write(&file, "").expect("file");

    assert!(folder_command(&file).is_err());
    assert!(folder_command(&dir.path().join("sumiu")).is_err());
    assert!(folder_command(std::path::Path::new("relativa")).is_err());
}
