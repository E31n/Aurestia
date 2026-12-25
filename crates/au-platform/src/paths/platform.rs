//! The desktop device: its folders, secrets and what the core asks of it.

use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use au_contracts::engine::SystemWarning;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::platform::{Battery, Dirs, Network, Platform, SecretStore};
use au_contracts::rt::{BoxFut, Runtime};
use jiff::tz::TimeZone;
use tokio::sync::watch;

use crate::battery;
use crate::network;
use crate::secrets::{Keychain, KeyringSecrets};

use super::{Paths, dirs_from};

/// The platform on Windows, Linux and macOS.
pub struct DesktopPlatform {
    dirs: Dirs,
    secrets: Arc<KeyringSecrets>,
    warnings: watch::Sender<Vec<SystemWarning>>,
    device_name: String,
    rt: Arc<dyn Runtime>,
    /// Both begin when somebody first asks, and end with the platform.
    network: OnceLock<network::Watch<Network>>,
    battery: OnceLock<battery::Watch<Option<Battery>>>,
}

impl DesktopPlatform {
    /// Uses the system keychain, or a private file when there is none.
    pub fn new(paths: Paths, rt: Arc<dyn Runtime>) -> Result<Arc<Self>, CoreError> {
        let secrets = Arc::new(KeyringSecrets::new(&paths.config, paths.are_usual()));
        Self::assemble(paths, secrets, rt)
    }

    /// As [`DesktopPlatform::new`], with a keychain chosen by the caller. Tests use this so they never touch the
    /// user's real keychain.
    pub fn with_keychain(
        paths: Paths,
        keychain: Arc<dyn Keychain>,
        rt: Arc<dyn Runtime>,
    ) -> Result<Arc<Self>, CoreError> {
        let secrets = Arc::new(KeyringSecrets::with_keychain(keychain, &paths.config));
        Self::assemble(paths, secrets, rt)
    }

    fn assemble(paths: Paths, secrets: Arc<KeyringSecrets>, rt: Arc<dyn Runtime>) -> Result<Arc<Self>, CoreError> {
        for dir in [&paths.config, &paths.data, &paths.cache, &paths.logs] {
            std::fs::create_dir_all(dir).map_err(|err| folder_error(&err))?;
        }
        let initial = if secrets.uses_file() {
            vec![SystemWarning::SecretsInFile]
        } else {
            Vec::new()
        };
        let (warnings, _) = watch::channel(initial);
        Ok(Arc::new(Self {
            dirs: dirs_from(&paths),
            secrets,
            warnings,
            device_name: device_name(),
            rt,
            network: OnceLock::new(),
            battery: OnceLock::new(),
        }))
    }
}

impl Platform for DesktopPlatform {
    fn dirs(&self) -> Dirs {
        self.dirs.clone()
    }

    fn device_name(&self) -> String {
        self.device_name.clone()
    }

    fn secrets(&self) -> Arc<dyn SecretStore> {
        self.secrets.clone()
    }

    fn network(&self) -> watch::Receiver<Network> {
        let watch = self.network.get_or_init(|| network::watch(self.rt.clone()));
        watch.receiver.clone()
    }

    fn battery(&self) -> watch::Receiver<Option<Battery>> {
        let watch = self.battery.get_or_init(|| battery::watch(self.rt.clone()));
        watch.receiver.clone()
    }

    fn utc_offset_min(&self, at: UnixMs) -> i32 {
        jiff::Timestamp::from_millisecond(at).map_or(0, |at| TimeZone::system().to_offset(at).seconds() / 60)
    }

    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>> {
        self.warnings.subscribe()
    }

    fn read_chosen<'a>(&'a self, path: &'a str, max_bytes: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(std::future::ready(read_chosen(path, max_bytes)))
    }
}

fn read_chosen(path: &str, max_bytes: u64) -> Result<Vec<u8>, CoreError> {
    let path = Path::new(path);
    let meta = std::fs::metadata(path).map_err(|err| read_error(&err))?;
    if meta.is_dir() {
        return Err(CoreError::new(ErrorCode::InvalidInput, "this is a folder, not a file"));
    }
    if meta.len() > max_bytes {
        return Err(CoreError::new(ErrorCode::InvalidInput, "this file is too large"));
    }
    let file = std::fs::File::open(path).map_err(|err| read_error(&err))?;
    let limit = max_bytes.saturating_add(1);
    let mut reader = file.take(limit);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).map_err(|err| read_error(&err))?;
    if bytes.len() as u64 > max_bytes {
        return Err(CoreError::new(ErrorCode::InvalidInput, "this file is too large"));
    }
    Ok(bytes)
}

fn read_error(err: &std::io::Error) -> CoreError {
    match err.kind() {
        std::io::ErrorKind::NotFound => CoreError::new(ErrorCode::NotFound, "there is no such file"),
        std::io::ErrorKind::PermissionDenied => {
            CoreError::new(ErrorCode::PermissionDenied, "the app is not allowed to read this file")
        }
        _ => CoreError::new(ErrorCode::Internal, "the file could not be read"),
    }
}

fn folder_error(err: &std::io::Error) -> CoreError {
    let code = match err.kind() {
        std::io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
        std::io::ErrorKind::StorageFull => ErrorCode::StorageFull,
        _ => ErrorCode::Internal,
    };
    CoreError::new(code, "cannot make the app's folders")
}

#[cfg(windows)]
fn device_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Unknown".to_owned())
}

#[cfg(not(windows))]
fn device_name() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .filter(|name| !name.is_empty())
        .or_else(|| {
            std::fs::read_to_string("/proc/sys/kernel/hostname")
                .ok()
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty())
        })
        .unwrap_or_else(|| "Unknown".to_owned())
}
