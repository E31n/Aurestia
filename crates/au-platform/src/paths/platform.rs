//! The desktop device: its folders, secrets and what the core asks of it.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use au_contracts::engine::SystemWarning;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::platform::{Battery, Dirs, Network, Platform, SecretStore};
use au_contracts::rt::BoxFut;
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
}

impl DesktopPlatform {
    /// Uses the system keychain, or a private file when there is none.
    pub fn new(paths: Paths) -> Result<Arc<Self>, CoreError> {
        let secrets = Arc::new(KeyringSecrets::new(&paths.config));
        Self::assemble(paths, secrets)
    }

    /// As [`DesktopPlatform::new`], with a keychain chosen by the caller. Tests use this so they never touch the
    /// user's real keychain.
    pub fn with_keychain(paths: Paths, keychain: Arc<dyn Keychain>) -> Result<Arc<Self>, CoreError> {
        let secrets = Arc::new(KeyringSecrets::with_keychain(keychain, &paths.config));
        Self::assemble(paths, secrets)
    }

    fn assemble(paths: Paths, secrets: Arc<KeyringSecrets>) -> Result<Arc<Self>, CoreError> {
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
        network::watch()
    }

    fn battery(&self) -> watch::Receiver<Option<Battery>> {
        battery::watch()
    }

    fn utc_offset_min(&self, at: UnixMs) -> i32 {
        utc_offset_min(at)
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
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "this is a folder, not a file",
        ));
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
        std::io::ErrorKind::PermissionDenied => CoreError::new(
            ErrorCode::PermissionDenied,
            "the app is not allowed to read this file",
        ),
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

#[cfg(windows)]
fn utc_offset_min(at: UnixMs) -> i32 {
    offset::minutes(at)
}

#[cfg(unix)]
fn utc_offset_min(at: UnixMs) -> i32 {
    use std::ffi::c_char;

    #[repr(C)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: i64,
        tm_zone: *const c_char,
    }

    // SAFETY: this declares the documented POSIX signature; callers pass live pointers.
    unsafe extern "C" {
        fn localtime_r(time: *const i64, result: *mut Tm) -> *mut Tm;
    }

    let seconds = at.div_euclid(1000);
    let mut tm = Tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    };
    // SAFETY: `seconds` and `tm` are valid for the call; `localtime_r` writes into the caller's buffer and
    // returns a pointer to it (or null on failure), so no static state is shared.
    let result = unsafe { localtime_r(&seconds, &mut tm) };
    if result.is_null() {
        return 0;
    }
    let _ = (
        tm.tm_sec, tm.tm_min, tm.tm_hour, tm.tm_mday, tm.tm_mon, tm.tm_year, tm.tm_wday, tm.tm_yday, tm.tm_isdst,
        tm.tm_zone,
    );
    i32::try_from(tm.tm_gmtoff / 60).unwrap_or(0)
}

#[cfg(not(any(windows, unix)))]
fn utc_offset_min(_: UnixMs) -> i32 {
    0
}

#[cfg(windows)]
mod offset {
    use au_contracts::ids::UnixMs;

    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[link(name = "kernel32")]
    // SAFETY: this declares the documented kernel32 signature; callers pass live pointers.
    unsafe extern "system" {
        #[link_name = "SystemTimeToTzSpecificLocalTime"]
        fn system_time_to_tz_specific_local_time(
            time_zone: *const core::ffi::c_void,
            universal: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
    }

    pub(super) fn minutes(at: UnixMs) -> i32 {
        let utc = system_time(at);
        let mut local = SystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        // SAFETY: both pointers point to live, aligned `SystemTime` values; the API writes only to
        // `local`, and a null time zone selects the current system time zone.
        let ok = unsafe { system_time_to_tz_specific_local_time(core::ptr::null(), &utc, &mut local) };
        if ok == 0 {
            return 0;
        }
        let _ = (
            utc.day_of_week,
            utc.milliseconds,
            local.day_of_week,
            local.milliseconds,
        );
        minutes_between(&utc, &local)
    }

    fn system_time(at: UnixMs) -> SystemTime {
        let total_seconds = at.div_euclid(1000);
        let days = total_seconds.div_euclid(86_400);
        let seconds = total_seconds.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        let milliseconds = at.rem_euclid(1000) as u16;
        SystemTime {
            year: year.clamp(1601, 30_827) as u16,
            month: month as u16,
            day_of_week: (days + 4).rem_euclid(7) as u16,
            day: day as u16,
            hour: (seconds / 3600) as u16,
            minute: ((seconds % 3600) / 60) as u16,
            second: (seconds % 60) as u16,
            milliseconds,
        }
    }

    fn civil_from_days(days: i64) -> (i64, i64, i64) {
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let year = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = if month <= 2 { year + 1 } else { year };
        (year, month, day)
    }

    fn minutes_between(utc: &SystemTime, local: &SystemTime) -> i32 {
        let utc_minutes = days_from_civil(utc.year.into(), utc.month.into(), utc.day.into()) * 1440
            + i64::from(utc.hour) * 60
            + i64::from(utc.minute);
        let local_minutes = days_from_civil(local.year.into(), local.month.into(), local.day.into()) * 1440
            + i64::from(local.hour) * 60
            + i64::from(local.minute);
        i32::try_from(local_minutes - utc_minutes).unwrap_or(0)
    }

    fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
        let year = if month <= 2 { year - 1 } else { year };
        let era = if year >= 0 { year } else { year - 399 } / 400;
        let yoe = year - era * 400;
        let mp = if month > 2 { month - 3 } else { month + 9 };
        let doy = (153 * mp + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }
}
