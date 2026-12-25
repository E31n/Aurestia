//! Passwords in the keychain, or in a private file when there is no keychain.

mod fallback;
mod keychain;

use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Secret, SecretStore};
use au_contracts::rt::BoxFut;

pub use self::keychain::{Keychain, MemoryKeychain};

const FALLBACK_FILE: &str = "secrets.json";

fn service(config_dir: &Path, usual_place: bool) -> String {
    if usual_place {
        return keychain::SERVICE.to_owned();
    }
    let place = std::path::absolute(config_dir).unwrap_or_else(|_| config_dir.to_owned());
    format!("{} in {}", keychain::SERVICE, place.display())
}

enum Backend {
    Keychain(Arc<dyn Keychain>),
    File(fallback::SecretFile),
}

/// Secrets in the system keychain under a name of the app and its profile, keyed by the secret's key. Without a keychain they go
/// into a file only the current user can read, and [`KeyringSecrets::uses_file`] says so.
pub struct KeyringSecrets {
    backend: Backend,
    lock: Mutex<()>,
}

impl KeyringSecrets {
    /// Uses the system keychain. `config_dir` holds the fallback file when there is none. A portable copy or
    /// another profile numbers its sources from 1 as well, so it keeps its passwords under a name of its own.
    pub fn new(config_dir: &Path, usual_place: bool) -> Self {
        let service = service(config_dir, usual_place);
        Self::with_keychain(Arc::new(keychain::SystemKeychain { service }), config_dir)
    }

    /// Uses the keychain given by the caller. Tests pass a keychain that lives in memory, or none at all.
    pub fn with_keychain(keychain: Arc<dyn Keychain>, config_dir: &Path) -> Self {
        let backend = if keychain.available() {
            Backend::Keychain(keychain)
        } else {
            Backend::File(fallback::SecretFile::new(config_dir.join(FALLBACK_FILE)))
        };
        Self {
            backend,
            lock: Mutex::new(()),
        }
    }

    /// True when secrets are kept in a file because there is no system keychain.
    pub fn uses_file(&self) -> bool {
        matches!(&self.backend, Backend::File(_))
    }

    /// The fallback file, when [`KeyringSecrets::uses_file`] is true.
    pub fn fallback_path(&self) -> Option<&Path> {
        match &self.backend {
            Backend::File(file) => Some(file.path()),
            Backend::Keychain(_) => None,
        }
    }

    fn get_now(&self, key: &str) -> Result<Option<Secret>, CoreError> {
        check_key(key)?;
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        match &self.backend {
            Backend::Keychain(keychain) => keychain.get(key).map(|value| value.map(Secret::new)),
            Backend::File(file) => file.get(key).map(|value| value.map(Secret::new)),
        }
    }

    fn set_now(&self, key: &str, value: &Secret) -> Result<(), CoreError> {
        check_key(key)?;
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        match &self.backend {
            Backend::Keychain(keychain) => keychain.set(key, value.expose()),
            Backend::File(file) => file.set(key, value.expose()),
        }
    }

    fn delete_now(&self, key: &str) -> Result<(), CoreError> {
        check_key(key)?;
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        match &self.backend {
            Backend::Keychain(keychain) => keychain.delete(key),
            Backend::File(file) => file.delete(key),
        }
    }
}

impl SecretStore for KeyringSecrets {
    fn get<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<Option<Secret>, CoreError>> {
        let result = self.get_now(key);
        Box::pin(std::future::ready(result))
    }

    fn set<'a>(&'a self, key: &'a str, value: &'a Secret) -> BoxFut<'a, Result<(), CoreError>> {
        let result = self.set_now(key, value);
        Box::pin(std::future::ready(result))
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        let result = self.delete_now(key);
        Box::pin(std::future::ready(result))
    }
}

impl fmt::Debug for KeyringSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let backend = if self.uses_file() { "file" } else { "keychain" };
        f.debug_struct("KeyringSecrets").field("backend", &backend).finish()
    }
}

fn check_key(key: &str) -> Result<(), CoreError> {
    if key.is_empty() || key.len() > 512 || key.chars().any(char::is_control) {
        return Err(CoreError::new(ErrorCode::InvalidInput, "the secret key is not valid"));
    }
    Ok(())
}
