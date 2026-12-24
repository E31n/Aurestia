//! A device that does what the test wants.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::engine::SystemWarning;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::platform::{Battery, Dirs, Network, Platform, Secret, SecretStore};
use au_contracts::rt::BoxFut;
use tokio::sync::watch;

use crate::{files, lock, now};

/// It has mains, a network that costs nothing, and lies in UTC+05:30, so that nobody forgets time zones.
pub struct FakePlatform {
    network: watch::Sender<Network>,
    battery: watch::Sender<Option<Battery>>,
    warnings: watch::Sender<Vec<SystemWarning>>,
    secrets: Arc<FakeSecrets>,
    chosen: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl FakePlatform {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            network: watch::Sender::new(Network::Unmetered),
            battery: watch::Sender::new(None),
            warnings: watch::Sender::new(Vec::new()),
            secrets: Arc::default(),
            chosen: Mutex::default(),
        })
    }

    pub fn set_network(&self, network: Network) {
        self.network.send_replace(network);
    }

    pub fn set_battery(&self, battery: Option<Battery>) {
        self.battery.send_replace(battery);
    }

    pub fn warn(&self, warnings: Vec<SystemWarning>) {
        self.warnings.send_replace(warnings);
    }

    /// The user picks this file, wherever it is.
    pub fn choose(&self, path: &str, bytes: Vec<u8>) {
        lock(&self.chosen).insert(path.into(), bytes);
    }
}

impl Platform for FakePlatform {
    fn dirs(&self) -> Dirs {
        files::dirs()
    }

    fn device_name(&self) -> String {
        "Test device".into()
    }

    fn secrets(&self) -> Arc<dyn SecretStore> {
        self.secrets.clone()
    }

    fn network(&self) -> watch::Receiver<Network> {
        self.network.subscribe()
    }

    fn battery(&self) -> watch::Receiver<Option<Battery>> {
        self.battery.subscribe()
    }

    fn utc_offset_min(&self, _: UnixMs) -> i32 {
        330
    }

    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>> {
        self.warnings.subscribe()
    }

    fn read_chosen<'a>(&'a self, path: &'a str, max_bytes: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        now(match lock(&self.chosen).get(path) {
            Some(bytes) if bytes.len() as u64 <= max_bytes => Ok(bytes.clone()),
            Some(_) => Err(CoreError::new(ErrorCode::InvalidInput, "this file is too large")),
            None => Err(CoreError::new(ErrorCode::NotFound, "nobody picked this file")),
        })
    }
}

/// A keychain that forgets everything with the test.
#[derive(Default)]
pub struct FakeSecrets {
    kept: Mutex<BTreeMap<String, Secret>>,
}

impl SecretStore for FakeSecrets {
    fn get<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<Option<Secret>, CoreError>> {
        now(Ok(lock(&self.kept).get(key).cloned()))
    }

    fn set<'a>(&'a self, key: &'a str, value: &'a Secret) -> BoxFut<'a, Result<(), CoreError>> {
        lock(&self.kept).insert(key.into(), value.clone());
        now(Ok(()))
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        lock(&self.kept).remove(key);
        now(Ok(()))
    }
}
