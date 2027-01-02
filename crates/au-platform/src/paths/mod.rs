//! Folders of the app.

mod disk;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod location;
pub mod logs;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod platform;
#[cfg(windows)]
pub(crate) mod win_acl;

use std::path::{Path, PathBuf};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Dirs;

pub use self::disk::DiskFiles;
pub use self::logs::{LogWriter, MAX_LOG_BYTES, MAX_LOG_FILES, redact};
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub use self::platform::DesktopPlatform;

/// A file with this name next to the program keeps everything beside the program.
pub const PORTABLE_MARKER: &str = "aurestia-portable";

/// Where the app keeps its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
}

impl Paths {
    /// Folders where the system expects the app's files. A file named [`PORTABLE_MARKER`] next to the program keeps
    /// everything beside it instead.
    pub fn system() -> Result<Self, CoreError> {
        let exe = std::env::current_exe().map_err(|_| folder_error())?;
        Self::for_program(&exe)
    }

    /// As [`Paths::system`], for the program at `exe`. Tests pass a made-up program path so they never touch the
    /// user's real folders.
    pub fn for_program(exe: &Path) -> Result<Self, CoreError> {
        let dir = exe.parent().unwrap_or_else(|| Path::new("."));
        if dir.join(PORTABLE_MARKER).is_file() {
            Ok(Self::portable(dir))
        } else {
            Self::platform_defaults()
        }
    }

    /// Whether these are the folders of the installed app, wherever the user has moved them, and not those of a portable
    /// copy or a second profile.
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    pub(crate) fn are_usual(&self) -> bool {
        location::Location::system()
            .and_then(|location| location.paths())
            .is_ok_and(|usual| usual.config == self.config)
    }

    /// Everything beside `dir`, for a portable copy.
    pub fn portable(dir: &Path) -> Self {
        Self {
            config: dir.join("config"),
            data: dir.join("data"),
            cache: dir.join("cache"),
            logs: dir.join("logs"),
        }
    }
}

pub(crate) fn dirs_from(paths: &Paths) -> Dirs {
    Dirs {
        data: paths.data.to_string_lossy().into_owned(),
        cache: paths.cache.to_string_lossy().into_owned(),
        logs: paths.logs.to_string_lossy().into_owned(),
    }
}

#[cfg(windows)]
impl Paths {
    fn platform_defaults() -> Result<Self, CoreError> {
        let roaming = env_path("APPDATA")
            .or_else(|| env_path("USERPROFILE").map(|dir| dir.join("AppData").join("Roaming")))
            .ok_or_else(folder_error)?;
        let local = env_path("LOCALAPPDATA")
            .or_else(|| env_path("USERPROFILE").map(|dir| dir.join("AppData").join("Local")))
            .ok_or_else(folder_error)?;
        let roaming = roaming.join("Aurestia");
        let local = local.join("Aurestia");
        Ok(Self {
            config: roaming.join("config"),
            data: roaming.join("data"),
            cache: local.join("cache"),
            logs: local.join("logs"),
        })
    }
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
impl Paths {
    fn platform_defaults() -> Result<Self, CoreError> {
        let home = home_dir().ok_or_else(folder_error)?;
        let config = env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let data = env_path("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local").join("share"));
        let cache = env_path("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache"));
        let state = env_path("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local").join("state"));
        Ok(Self {
            config: config.join("aurestia"),
            data: data.join("aurestia"),
            cache: cache.join("aurestia"),
            logs: state.join("aurestia").join("logs"),
        })
    }
}

#[cfg(target_os = "macos")]
impl Paths {
    fn platform_defaults() -> Result<Self, CoreError> {
        let home = home_dir().ok_or_else(folder_error)?;
        let support = home.join("Library").join("Application Support").join("Aurestia");
        Ok(Self {
            config: support.join("config"),
            data: support.join("data"),
            cache: home.join("Library").join("Caches").join("Aurestia"),
            logs: home.join("Library").join("Logs").join("Aurestia"),
        })
    }
}

#[cfg(target_os = "android")]
impl Paths {
    fn platform_defaults() -> Result<Self, CoreError> {
        Err(CoreError::new(
            ErrorCode::Unsupported,
            "the app hands its folders over on Android",
        ))
    }
}

#[cfg(not(any(windows, unix)))]
impl Paths {
    fn platform_defaults() -> Result<Self, CoreError> {
        Err(CoreError::new(
            ErrorCode::Unsupported,
            "there are no system folders on this platform",
        ))
    }
}

pub(crate) fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(windows)]
pub(crate) fn home_dir() -> Option<PathBuf> {
    env_path("USERPROFILE")
}

#[cfg(not(windows))]
pub(crate) fn home_dir() -> Option<PathBuf> {
    env_path("HOME")
}

pub(crate) fn folder_error() -> CoreError {
    CoreError::new(ErrorCode::Internal, "cannot find the app's folders")
}
