//! A private socket and an advisory lock held across socket creation and cleanup.

use std::ffi::OsString;
use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{ACK, forward, read_frame, safe_name};

/// Keeps the lock until the listener has stopped and its socket has been removed.
pub struct InstanceGuard {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    path: PathBuf,
    _lock: File,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.path);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
        // Keep the lock file itself. Unlinking it would let contenders lock different inodes.
    }
}

pub(super) fn start(
    name: &str,
    args: &[OsString],
    on_second: impl Fn(Vec<OsString>) + Send + 'static,
) -> io::Result<Option<InstanceGuard>> {
    let dir = runtime_dir()?;
    let name = safe_name(name);
    let path = dir.join(format!("{name}.sock"));
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(format!("{name}.lock")))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::Error(error)) => return Err(error),
            Err(TryLockError::WouldBlock) => {}
        }
        match UnixStream::connect(&path) {
            Ok(mut stream) => {
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                stream.set_write_timeout(Some(Duration::from_secs(5)))?;
                forward(&mut stream, args)?;
                return Ok(None);
            }
            // The owner may still be binding, or may have just exited. Retry the lock first.
            Err(e)
                if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused)
                    && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(10))
            }
            Err(error) => return Err(error),
        }
    }

    // Only the exclusive lock holder can retire a socket left behind by a crash.
    if let Ok(meta) = path.symlink_metadata()
        && meta.file_type().is_socket()
    {
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    let stop = Arc::new(AtomicBool::new(false));
    let serve_stop = stop.clone();
    let thread = thread::Builder::new()
        .name("aurestia-instance".into())
        .spawn(move || serve(listener, serve_stop, on_second))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&path);
        })?;
    Ok(Some(InstanceGuard {
        stop,
        thread: Some(thread),
        path,
        _lock: lock,
    }))
}

fn serve(listener: UnixListener, stop: Arc<AtomicBool>, on_second: impl Fn(Vec<OsString>)) {
    while !stop.load(Ordering::SeqCst) {
        let Ok((mut stream, _)) = listener.accept() else {
            continue;
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        if let Some(args) = read_frame(&mut stream) {
            on_second(args);
            let _ = stream.write_all(&[ACK]);
        }
    }
}

fn runtime_dir() -> io::Result<PathBuf> {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: POSIX geteuid has no arguments or preconditions.
    let uid = unsafe { geteuid() };
    // Use a short, stable address even when launchers disagree on TMPDIR or XDG_RUNTIME_DIR.
    let dir = Path::new("/tmp").join(format!("aurestia-{uid}"));
    match DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let metadata = dir.symlink_metadata()?;
    if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}
