//! The system keychain behind the secret store.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::{MaybeSend, MaybeSync};

pub(crate) const SERVICE: &str = "Aurestia";

/// What [`KeyringSecrets`](super::KeyringSecrets) needs from a keychain. A test can supply one that lives in
/// memory, or one that says there is no keychain.
pub trait Keychain: MaybeSend + MaybeSync {
    fn available(&self) -> bool;
    fn get(&self, key: &str) -> Result<Option<String>, CoreError>;
    fn set(&self, key: &str, value: &str) -> Result<(), CoreError>;
    fn delete(&self, key: &str) -> Result<(), CoreError>;
}

/// The keychain of the system. `service` is the name it keeps our secrets under.
pub(crate) struct SystemKeychain {
    pub service: String,
}

impl SystemKeychain {
    fn entry(&self, key: &str) -> keyring::Result<keyring::Entry> {
        keyring::Entry::new(&self.service, key)
    }
}

impl Keychain for SystemKeychain {
    fn available(&self) -> bool {
        keyring::Entry::store_status().is_ok()
    }

    fn get(&self, key: &str) -> Result<Option<String>, CoreError> {
        match self.entry(key).and_then(|entry| entry.get_password()) {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(describe(err, "read")),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), CoreError> {
        self.entry(key)
            .and_then(|entry| entry.set_password(value))
            .map_err(|err| describe(err, "write"))
    }

    fn delete(&self, key: &str) -> Result<(), CoreError> {
        match self.entry(key).and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(describe(err, "delete")),
        }
    }
}

fn describe(err: keyring::Error, action: &str) -> CoreError {
    let code = match err {
        keyring::Error::NoStorageAccess(_) => ErrorCode::PermissionDenied,
        keyring::Error::NoDefaultStore | keyring::Error::NotSupportedByStore(_) => ErrorCode::Unsupported,
        keyring::Error::NoEntry => ErrorCode::NotFound,
        keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(..) | keyring::Error::BadStoreFormat(_) => {
            ErrorCode::Corrupt
        }
        keyring::Error::TooLong(..) | keyring::Error::Invalid(..) => ErrorCode::InvalidInput,
        keyring::Error::Ambiguous(_) => ErrorCode::Conflict,
        _ => ErrorCode::Internal,
    };
    CoreError::new(code, format!("the system keychain could not {action} a secret"))
}

/// Forgets everything when it is dropped. For tests, which must not leave anything with the system.
#[derive(Default)]
pub struct MemoryKeychain(Mutex<BTreeMap<String, String>>);

impl MemoryKeychain {
    fn all(&self) -> MutexGuard<'_, BTreeMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        true
    }

    fn get(&self, key: &str) -> Result<Option<String>, CoreError> {
        Ok(self.all().get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), CoreError> {
        self.all().insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), CoreError> {
        self.all().remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::service;

    #[test]
    fn a_second_profile_has_a_name_of_its_own() {
        let usual = service(Path::new("config"), true);
        let (one, other) = (service(Path::new("one"), false), service(Path::new("other"), false));
        assert_eq!(usual, "Aurestia", "passwords of today are still found");
        assert!(one != usual && other != usual && one != other);
    }
}
