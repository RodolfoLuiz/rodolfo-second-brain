use std::sync::Arc;

use adapter_google::{Endpoints, SystemBrowser, ThreadWait};
use adapter_system::CredentialVault;
use kernel::{Secret, SecretError, SecretStore};

use crate::GoogleSetup;

pub(crate) fn google_setup() -> GoogleSetup {
    let real = GoogleSetup {
        endpoints: Endpoints::google(),
        secrets: vault(),
        browser: Arc::new(SystemBrowser),
        wait: Arc::new(|cancel| Arc::new(ThreadWait::new(cancel))),
    };
    #[cfg(all(debug_assertions, feature = "fake-google"))]
    let real = test_doubles::replace(real);
    real
}

// A vault that does not open only disables Google; the rest of the app keeps working.
fn vault() -> Arc<dyn SecretStore> {
    match CredentialVault::new(CredentialVault::SERVICE) {
        Ok(vault) => Arc::new(vault),
        Err(error) => Arc::new(NoVault(error)),
    }
}

struct NoVault(SecretError);

impl SecretStore for NoVault {
    fn get(&self, _key: &str) -> Result<Option<Secret>, SecretError> {
        Err(self.0.clone())
    }

    fn set(&self, _key: &str, _value: &Secret) -> Result<(), SecretError> {
        Err(self.0.clone())
    }

    fn delete(&self, _key: &str) -> Result<(), SecretError> {
        Err(self.0.clone())
    }
}

// Window tests never reach the user's vault, the real browser or Google.
#[cfg(all(debug_assertions, feature = "fake-google"))]
mod test_doubles {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, PoisonError};

    use adapter_google::{Browser, BrowserFailed, Endpoints};
    use kernel::{Secret, SecretError, SecretStore};

    use crate::GoogleSetup;

    #[derive(Default)]
    struct MemoryVault(Mutex<HashMap<String, Secret>>);

    impl SecretStore for MemoryVault {
        fn get(&self, key: &str) -> Result<Option<Secret>, SecretError> {
            Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned())
        }

        fn set(&self, key: &str, value: &Secret) -> Result<(), SecretError> {
            let mut secrets = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            secrets.insert(key.to_owned(), value.clone());
            Ok(())
        }

        fn delete(&self, key: &str) -> Result<(), SecretError> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(key);
            Ok(())
        }
    }

    struct FileBrowser(PathBuf);

    impl Browser for FileBrowser {
        fn open(&self, url: &str) -> Result<(), BrowserFailed> {
            std::fs::write(&self.0, url).map_err(|_| BrowserFailed)
        }
    }

    pub(super) fn replace(mut setup: GoogleSetup) -> GoogleSetup {
        if std::env::var_os("BRAIN_TEST_MEMORY_VAULT").is_some() {
            setup.secrets = Arc::new(MemoryVault::default());
        }
        if let Some(file) = std::env::var_os("BRAIN_TEST_BROWSER") {
            setup.browser = Arc::new(FileBrowser(file.into()));
        }
        let port = std::env::var("BRAIN_TEST_GOOGLE_PORT").ok();
        if let Some(port) = port.and_then(|port| port.parse().ok()) {
            setup.endpoints = Endpoints::loopback(port);
        }
        setup
    }
}
