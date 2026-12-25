//! Only one running copy.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as platform;
#[cfg(windows)]
use self::windows as platform;

use std::fmt;

/// The largest argument list the second copy may send.
const MAX_MESSAGE_BYTES: usize = 64 * 1024;
const ACK: u8 = 1;

#[cfg(unix)]
pub use self::unix::InstanceGuard;
#[cfg(windows)]
pub use self::windows::InstanceGuard;

/// Another copy of the app holds the lock. Its arguments were handed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlreadyRunning;

impl fmt::Display for AlreadyRunning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Aurestia is already running")
    }
}

impl std::error::Error for AlreadyRunning {}

/// Claims the single-instance lock called `name`. When another copy holds it, this copy's arguments are sent to
/// that copy's `on_second` handler and `Err(AlreadyRunning)` is returned; the caller should exit.
pub fn single_instance(
    name: &str,
    on_second: impl Fn(Vec<String>) + Send + 'static,
) -> Result<InstanceGuard, AlreadyRunning> {
    platform::start(name, on_second)
}

fn current_args() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|arg| {
            // The other copy was started in another folder.
            let path = std::path::Path::new(&arg);
            let whole = path.exists().then(|| std::path::absolute(path).ok()).flatten();
            whole.map_or_else(
                || arg.to_string_lossy().into_owned(),
                |path| path.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

fn encode_args(args: &[String]) -> Vec<u8> {
    let mut payload = serde_json::to_vec(args).unwrap_or_else(|_| b"[]".to_vec());
    if payload.len() > MAX_MESSAGE_BYTES {
        payload = b"[]".to_vec();
    }
    let length = u32::try_from(payload.len()).unwrap_or(0);
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(&payload);
    frame
}

fn read_frame(reader: &mut impl std::io::Read) -> Option<Vec<String>> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header).ok()?;
    let length = usize::try_from(u32::from_be_bytes(header)).ok()?;
    if length == 0 || length > MAX_MESSAGE_BYTES {
        return None;
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload).ok()?;
    serde_json::from_slice::<Vec<String>>(&payload).ok()
}

fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.chars().all(|ch| ch == '.') {
        "aurestia".to_owned()
    } else {
        cleaned
    }
}
