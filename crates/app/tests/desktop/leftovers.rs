use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread;
use std::time::Duration;

use crate::backup::{confirm, fill, open_backup, press};
use crate::harness::{App, Home, remove_folder, serial, successors, wait_for};

#[test]
fn a_pasta_de_um_teste_e_apagada_mesmo_com_um_arquivo_ainda_preso() {
    let home = Home::new();
    let folder = home.path().to_owned();
    let held = folder.join("preso");
    fs::write(&held, "x").expect("file");
    let handle = OpenOptions::new().read(true).share_mode(0).open(&held).expect("held");
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        drop(handle);
    });

    drop(home);

    release.join().expect("release");
    assert!(!folder.exists(), "{}", folder.display());
}

#[test]
fn reabertura_que_falha_nao_deixa_o_app_orfao_nem_a_pasta() {
    let _serial = serial();
    let home = Home::new();
    let folder = home.path().to_owned();
    let chosen = tempfile::tempdir().expect("chosen");
    let mut app = App::ready(&home);
    let parent = app.pid();
    open_backup(&mut app);
    fill(&mut app, "backup-folder", &chosen.path().display().to_string());
    press(&mut app, "Fazer backup agora");
    app.wait_text("#backup-report", "Backup concluído em");
    press(&mut app, "Ver backups da pasta");
    app.wait("document.querySelector('.list button') !== null");
    app.page.eval("document.querySelector('.list button').click()");
    app.wait("document.getElementById('restore-now') !== null");

    let failed = catch_unwind(AssertUnwindSafe(|| {
        app.relaunched(&home, |app| {
            confirm(app, "Restaurar e reabrir");
            wait_for("the new process", || successors(parent).first().copied());
            panic!("falha de propósito durante a reabertura");
        })
    }));

    assert!(failed.is_err());
    assert_eq!(successors(parent), Vec::<u32>::new());
    drop(home);
    assert!(!folder.exists(), "{}", folder.display());
}

#[test]
fn a_pasta_que_continua_presa_vira_erro_no_fim_do_prazo() {
    let folder = tempfile::tempdir().expect("folder");
    let held = folder.path().join("preso");
    fs::write(&held, "x").expect("file");
    let handle = OpenOptions::new().read(true).share_mode(0).open(&held).expect("held");

    let outcome = remove_folder(folder.path(), Duration::from_millis(300));

    assert!(outcome.is_err());
    assert!(held.exists());
    drop(handle);
}
