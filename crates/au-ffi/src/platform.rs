//! Keep platform failures on the error path. A failed key read is distinct from a missing key.
use au_contracts::engine::SystemWarning;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Battery, Dirs, Network, Platform, Secret, SecretStore};
use au_contracts::rt::BoxFut;
use au_engine::compose::android::{AndroidMedia, MusicRows};
use std::sync::Arc;
use tokio::sync::watch;

#[uniffi::export(callback_interface)]
pub trait Device: Send + Sync {
    fn folders(&self) -> String;
    fn name(&self) -> String;
    fn utc_offset(&self, at: i64) -> i32;
    fn secret(&self, key: String) -> Option<String>;
    fn save(&self, key: String, value: Option<String>) -> bool;
    fn chosen(&self, uri: String, limit: i64) -> Option<Vec<u8>>;
    fn scan_music(&self, roots: Vec<String>, sink: Arc<MusicSink>) -> Option<String>;
    fn music_cover(&self, uri: String) -> Option<Vec<u8>>;
}

#[derive(uniffi::Object)]
pub struct MusicSink(MusicRows);

#[uniffi::export]
impl MusicSink {
    pub fn cancelled(&self) -> bool {
        self.0.cancelled()
    }

    pub fn unchanged(&self, uri: String, size: i64, modified: i64) -> bool {
        self.0.unchanged(&uri, size, modified)
    }

    pub fn batch(&self, tracks: String, unchanged: Vec<String>) -> bool {
        serde_json::from_str(&tracks).is_ok_and(|rows| self.0.batch(rows, unchanged))
    }
}

struct Vault(Box<dyn Device>);

fn unavailable() -> CoreError {
    CoreError::new(ErrorCode::PermissionDenied, "device key unavailable")
}

impl SecretStore for Vault {
    fn get<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<Option<Secret>, CoreError>> {
        Box::pin(async move {
            let json = self.0.secret(key.into()).ok_or_else(unavailable)?;
            serde_json::from_str(&json).map_err(|_| unavailable())
        })
    }
    fn set<'a>(&'a self, key: &'a str, value: &'a Secret) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            self.0
                .save(key.into(), Some(value.expose().into()))
                .then_some(())
                .ok_or_else(unavailable)
        })
    }
    fn delete<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { self.0.save(key.into(), None).then_some(()).ok_or_else(unavailable) })
    }
}

pub struct Phone {
    dirs: Dirs,
    vault: Arc<Vault>,
    pub network: watch::Sender<Network>,
    pub battery: watch::Sender<Option<Battery>>,
    warnings: watch::Sender<Vec<SystemWarning>>,
}

impl Phone {
    pub fn new(device: Box<dyn Device>, network: &str, battery: &str) -> Result<Arc<Self>, serde_json::Error> {
        Ok(Arc::new(Self {
            dirs: serde_json::from_str(&device.folders())?,
            vault: Arc::new(Vault(device)),
            network: watch::channel(serde_json::from_str(network)?).0,
            battery: watch::channel(serde_json::from_str(battery)?).0,
            warnings: watch::channel(Vec::new()).0,
        }))
    }
}

impl AndroidMedia for Phone {
    fn scan_music(&self, roots: Vec<String>, rows: MusicRows) -> Result<(), CoreError> {
        match self.vault.0.scan_music(roots, Arc::new(MusicSink(rows))).as_deref() {
            None => Ok(()),
            Some("permission") => Err(CoreError::new(ErrorCode::PermissionDenied, "music access denied")),
            Some("cancelled") => Err(CoreError::new(ErrorCode::Cancelled, "music scan stopped")),
            Some(_) => Err(CoreError::new(
                ErrorCode::DeviceUnavailable,
                "cannot read music selection",
            )),
        }
    }

    fn music_cover(&self, uri: String) -> Option<Vec<u8>> {
        self.vault.0.music_cover(uri)
    }
}

impl Platform for Phone {
    fn dirs(&self) -> Dirs {
        self.dirs.clone()
    }
    fn device_name(&self) -> String {
        self.vault.0.name()
    }
    fn secrets(&self) -> Arc<dyn SecretStore> {
        self.vault.clone()
    }
    fn network(&self) -> watch::Receiver<Network> {
        self.network.subscribe()
    }
    fn battery(&self) -> watch::Receiver<Option<Battery>> {
        self.battery.subscribe()
    }
    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>> {
        self.warnings.subscribe()
    }
    fn utc_offset_min(&self, at: i64) -> i32 {
        self.vault.0.utc_offset(at)
    }
    fn read_chosen<'a>(&'a self, path: &'a str, max_bytes: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async move {
            self.vault
                .0
                .chosen(path.into(), i64::try_from(max_bytes).unwrap_or(i64::MAX))
                .filter(|data| data.len() as u64 <= max_bytes)
                .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "cannot read chosen document"))
        })
    }
}
