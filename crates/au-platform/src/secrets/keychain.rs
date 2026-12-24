//! The system keychain behind the secret store.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::{MaybeSend, MaybeSync};

const SERVICE: &str = "Aurestia";

/// What [`KeyringSecrets`](super::KeyringSecrets) needs from a keychain. A test can supply one that lives in
/// memory, or one that says there is no keychain.
pub trait Keychain: MaybeSend + MaybeSync {
    fn available(&self) -> bool;
    fn get(&self, key: &str) -> Result<Option<String>, CoreError>;
    fn set(&self, key: &str, value: &str) -> Result<(), CoreError>;
    fn delete(&self, key: &str) -> Result<(), CoreError>;
}

pub(crate) struct SystemKeychain;

impl Keychain for SystemKeychain {
    fn available(&self) -> bool {
        keyring::Entry::store_status().is_ok()
    }

    fn get(&self, key: &str) -> Result<Option<String>, CoreError> {
        match entry(key).and_then(|entry| entry.get_password()) {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(describe(err, "read")),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), CoreError> {
        entry(key)
            .and_then(|entry| entry.set_password(value))
            .map_err(|err| describe(err, "write"))
    }

    fn delete(&self, key: &str) -> Result<(), CoreError> {
        match entry(key).and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(describe(err, "delete")),
        }
    }
}

fn entry(key: &str) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, key)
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
