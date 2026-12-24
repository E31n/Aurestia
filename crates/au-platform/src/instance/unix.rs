//! A Unix socket in the runtime folder.

use std::fs::Permissions;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::{ACK, AlreadyRunning, current_args, encode_args, read_frame, safe_name};

/// Keeps the lock until it is dropped. Dropping it, or the process ending, releases the lock.
pub struct InstanceGuard {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    path: PathBuf,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the listener blocked in accept so the thread can see `stop`.
        let _ = UnixStream::connect(&self.path);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(super) fn start(
    name: &str,
    on_second: impl Fn(Vec<String>) + Send + 'static,
) -> Result<InstanceGuard, AlreadyRunning> {
    let dir = runtime_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return Err(AlreadyRunning);
    }
    let _ = std::fs::set_permissions(&dir, Permissions::from_mode(0o700));
    let path = dir.join(format!("{}.sock", safe_name(name)));
    let listener = bind(&path)?;
    let _ = std::fs::set_permissions(&path, Permissions::from_mode(0o600));
    let stop = Arc::new(AtomicBool::new(false));
    let serve_stop = stop.clone();
    let thread = match thread::Builder::new()
        .name("aurestia-instance".into())
        .spawn(move || serve(listener, serve_stop, on_second))
    {
        Ok(thread) => thread,
        Err(_) => {
            let _ = std::fs::remove_file(&path);
            return Err(AlreadyRunning);
        }
    };
    Ok(InstanceGuard {
        stop,
        thread: Some(thread),
        path,
    })
}

fn bind(path: &Path) -> Result<UnixListener, AlreadyRunning> {
    for _ in 0..8 {
        match UnixListener::bind(path) {
            Ok(listener) => return Ok(listener),
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => match UnixStream::connect(path) {
                Ok(mut stream) => {
                    forward(&mut stream);
                    return Err(AlreadyRunning);
                }
                Err(_) => {
                    // A copy that crashed left the socket behind. Remove it and try again.
                    let _ = std::fs::remove_file(path);
                }
            },
            Err(_) => return Err(AlreadyRunning),
        }
    }
    Err(AlreadyRunning)
}

fn forward(stream: &mut UnixStream) -> bool {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let frame = encode_args(&current_args());
    if stream.write_all(&frame).is_err() {
        return false;
    }
    if stream.flush().is_err() {
        return false;
    }
    let mut ack = [0u8; 1];
    stream.read_exact(&mut ack).is_ok()
}

fn serve(listener: UnixListener, stop: Arc<AtomicBool>, on_second: impl Fn(Vec<String>)) {
    while !stop.load(Ordering::SeqCst) {
        let (mut stream, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(_) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                continue;
            }
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        if let Some(args) = read_frame(&mut stream) {
            on_second(args);
            if stream.write_all(&[ACK]).is_ok() {
                let _ = stream.flush();
            }
        }
    }
}

fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir).join("aurestia");
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = crate::paths::home_dir() {
            return home.join("Library").join("Caches").join("Aurestia").join("run");
        }
    }
    std::env::temp_dir().join("aurestia-run")
}
