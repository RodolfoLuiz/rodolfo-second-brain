#![cfg(test)]

use std::time::{SystemTime, UNIX_EPOCH};

use adapter_system::CredentialVault;
use kernel::{Secret, SecretStore};

#[test]
fn segredo_maior_que_o_limite_do_windows_e_recusado_sem_ser_mostrado() {
    let vault = CredentialVault::new("rodolfo-second-brain-teste-limite").expect("vault");
    let secret = Secret::new("sentinela".repeat(300));

    let refused = vault.set("chave", &secret).expect_err("too large");

    assert!(!format!("{refused} {refused:?}").contains("sentinela"));
}

#[test]
#[ignore = "grava no Gerenciador de Credenciais do Windows"]
fn cofre_real_guarda_le_substitui_e_apaga() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).expect("time").as_nanos();
    let service = format!("rodolfo-second-brain-teste-{}-{nonce}", std::process::id());
    let vault = CredentialVault::new(&service).expect("vault");
    let largest = "x".repeat(2560);
    let outcome = (|| {
        assert!(vault.get("chave")?.is_none());
        vault.set("chave", &Secret::new("primeiro".to_owned()))?;
        vault.set("chave", &Secret::new(largest.clone()))?;
        let found = CredentialVault::new(&service)?.get("chave")?;
        assert_eq!(found.as_ref().map(Secret::expose), Some(largest.as_str()));
        Ok::<_, kernel::SecretError>(())
    })();

    vault.delete("chave").expect("delete");
    vault.delete("chave").expect("delete again");
    assert!(vault.get("chave").expect("get").is_none());
    outcome.expect("vault");
}
