use std::collections::HashMap;
use std::sync::Arc;

use kernel::{Secret, SecretError, SecretStore};
use keyring_core::api::CredentialStoreApi;
use keyring_core::{Entry, Error};
use windows_native_keyring_store::Store;

// CRED_MAX_CREDENTIAL_BLOB_SIZE of the Windows Credential Manager.
const MAX_SECRET_BYTES: usize = 2560;

pub struct CredentialVault {
    store: Arc<Store>,
    service: String,
}

impl CredentialVault {
    pub const SERVICE: &str = "rodolfo-second-brain";

    pub fn new(service: &str) -> Result<Self, SecretError> {
        Ok(Self {
            store: Store::new().map_err(|error| failed(&error))?,
            service: service.to_owned(),
        })
    }

    // Local persistence keeps the credential from roaming to other machines of a domain.
    fn entry(&self, key: &str) -> Result<Entry, SecretError> {
        let modifiers = HashMap::from([("persistence", "Local")]);
        let built = self.store.build(&self.service, key, Some(&modifiers));
        built.map_err(|error| failed(&error))
    }
}

impl SecretStore for CredentialVault {
    fn set(&self, key: &str, secret: &Secret) -> Result<(), SecretError> {
        let bytes = secret.expose().as_bytes();
        if bytes.len() > MAX_SECRET_BYTES {
            return Err(SecretError("o segredo é grande demais para o cofre".to_owned()));
        }
        self.entry(key)?.set_secret(bytes).map_err(|error| failed(&error))
    }

    fn get(&self, key: &str) -> Result<Option<Secret>, SecretError> {
        match self.entry(key)?.get_secret() {
            Ok(bytes) => String::from_utf8(bytes)
                .map(|text| Some(Secret::new(text)))
                .map_err(|_| SecretError("credencial ilegível".to_owned())),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(failed(&error)),
        }
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(failed(&error)),
        }
    }
}

// Some error variants carry the bytes of the credential, so none is repeated.
fn failed(error: &Error) -> SecretError {
    let kind = match error {
        Error::NoStorageAccess(_) => "sem acesso ao cofre",
        Error::TooLong(..) => "valor grande demais",
        _ => "operação recusada pelo Windows",
    };
    SecretError(kind.to_owned())
}
