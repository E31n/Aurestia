//! A login kept together in the keychain.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Secret;
use serde::{Deserialize, Serialize};

/// A user name and the secret of one login. Neither shows up in a log.
#[derive(Clone)]
pub struct Account {
    name: String,
    secret: Secret,
}

impl Account {
    pub fn new(name: impl Into<String>, secret: Secret) -> Self {
        Self {
            name: name.into(),
            secret,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn secret(&self) -> &Secret {
        &self.secret
    }

    /// What goes into the keychain: name and secret together in one secret.
    pub fn stored(&self) -> Result<Secret, CoreError> {
        let stored = Stored {
            name: self.name.clone(),
            key: self.secret.expose().to_owned(),
        };
        let text = serde_json::to_string(&stored)
            .map_err(|error| CoreError::new(ErrorCode::Internal, format!("a login cannot be written: {error}")))?;
        Ok(Secret::new(text))
    }

    /// Reads what [`stored`](Self::stored) wrote.
    pub fn load(stored: &Secret) -> Option<Self> {
        let Stored { name, key } = serde_json::from_str(stored.expose()).ok()?;
        if name.is_empty() || key.is_empty() {
            return None;
        }
        Some(Self::new(name, Secret::new(key)))
    }
}

#[derive(Serialize, Deserialize)]
struct Stored {
    name: String,
    key: String,
}
