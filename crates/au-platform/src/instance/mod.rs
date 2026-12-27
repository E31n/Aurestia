//! Only one running copy.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as platform;
#[cfg(windows)]
use self::windows as platform;

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};

use au_contracts::error::{CoreError, ErrorCode};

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
    single_instance_with_args(name, &current_args(), move |args| {
        on_second(args.into_iter().map(|arg| arg.to_string_lossy().into_owned()).collect());
    })
    .ok()
    .flatten()
    .ok_or(AlreadyRunning)
}

/// Claim an account-wide name or deliver an explicit request to its owner.
/// Only an acknowledged handoff returns `Ok(None)`. An error must not start a second player.
pub fn single_instance_with_args(
    name: &str,
    args: &[OsString],
    on_second: impl Fn(Vec<OsString>) + Send + 'static,
) -> Result<Option<InstanceGuard>, CoreError> {
    platform::start(name, args, on_second)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot start or contact the running player"))
}

fn current_args() -> Vec<OsString> {
    std::env::args_os()
        .skip(1)
        .map(|arg| {
            // The other copy was started in another folder.
            let path = std::path::Path::new(&arg);
            let whole = path.exists().then(|| std::path::absolute(path).ok()).flatten();
            whole.map_or(arg, std::path::PathBuf::into_os_string)
        })
        .collect()
}

fn forward(stream: &mut (impl Read + Write), args: &[OsString]) -> io::Result<()> {
    // Keep ordinary requests compact. Serde's native OsString representation preserves
    // Unix bytes and unpaired Windows surrogates when a filename isn't Unicode.
    let payload = match args.iter().map(|arg| arg.to_str()).collect::<Option<Vec<_>>>() {
        Some(text) => serde_json::to_vec(&text)?,
        None => serde_json::to_vec(args)?,
    };
    if payload.len() > MAX_MESSAGE_BYTES {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    stream.write_all(&(payload.len() as u32).to_be_bytes())?;
    stream.write_all(&payload)?;
    stream.flush()?;
    let mut reply = [0];
    stream.read_exact(&mut reply)?;
    if reply != [ACK] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn read_frame(reader: &mut impl Read) -> Option<Vec<OsString>> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header).ok()?;
    let length = usize::try_from(u32::from_be_bytes(header)).ok()?;
    if length == 0 || length > MAX_MESSAGE_BYTES {
        return None;
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload).ok()?;
    serde_json::from_slice::<Vec<String>>(&payload)
        .map(|args| args.into_iter().map(OsString::from).collect())
        .or_else(|_| serde_json::from_slice::<Vec<OsString>>(&payload))
        .ok()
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier, mpsc};
    use std::thread;

    use super::*;

    #[test]
    fn simultaneous_launches_elect_one_owner_and_forward_once() {
        const LAUNCHES: usize = 8;
        let name = format!("aurestia-race-{}", std::process::id());
        let ready = Arc::new(Barrier::new(LAUNCHES));
        let (tx, rx) = mpsc::channel();
        let launches: Vec<_> = (0..LAUNCHES)
            .map(|id| {
                let ready = ready.clone();
                let tx = tx.clone();
                let name = name.clone();
                thread::spawn(move || {
                    ready.wait();
                    single_instance_with_args(&name, &[id.to_string().into()], move |args| tx.send(args).unwrap())
                        .unwrap()
                        .map(|guard| (id, guard))
                })
            })
            .collect();
        let owners: Vec<_> = launches
            .into_iter()
            .filter_map(|launch| launch.join().unwrap())
            .collect();
        assert_eq!(owners.len(), 1);
        let mut requests: Vec<_> = rx.try_iter().collect();
        requests.sort();
        let expected: Vec<_> = (0..LAUNCHES)
            .filter(|id| *id != owners[0].0)
            .map(|id| vec![OsString::from(id.to_string())])
            .collect();
        assert_eq!(requests, expected);
        drop(owners);
        assert!(single_instance_with_args(&name, &[], |_| {}).unwrap().is_some());
    }

    #[test]
    fn oversized_request_is_not_acknowledged_as_an_empty_launch() {
        let name = format!("aurestia-limit-{}", std::process::id());
        let (tx, rx) = mpsc::channel();
        let _owner = single_instance_with_args(&name, &[], move |args| tx.send(args).unwrap())
            .unwrap()
            .unwrap();
        assert!(single_instance_with_args(&name, &["x".repeat(MAX_MESSAGE_BYTES).into()], |_| {}).is_err());
        assert!(single_instance_with_args(&name, &[], |_| {}).unwrap().is_none());
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Vec::<OsString>::new()]);
    }

    #[test]
    fn native_filenames_survive_handoff() {
        #[cfg(unix)]
        let file = {
            use std::os::unix::ffi::OsStringExt;
            OsString::from_vec(vec![0xff, b'.', b'w', b'a', b'v'])
        };
        #[cfg(windows)]
        let file = {
            use std::os::windows::ffi::OsStringExt;
            OsString::from_wide(&[0xd800, 46, 119, 97, 118])
        };
        let name = format!("aurestia-native-{}", std::process::id());
        let (tx, rx) = mpsc::channel();
        let _owner = single_instance_with_args(&name, &[], move |args| tx.send(args).unwrap())
            .unwrap()
            .unwrap();
        let files = [file, "music.wav".into()];
        assert!(single_instance_with_args(&name, &files, |_| {}).unwrap().is_none());
        assert_eq!(rx.try_recv().unwrap(), files);
    }
}
