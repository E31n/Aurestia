//! A named pipe only the current user can open.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    CallNamedPipeW, ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_MESSAGE,
    PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::PCWSTR;

use super::{ACK, AlreadyRunning, current_args, encode_args, read_frame, safe_name};

const PIPE_BUFFER_BYTES: u32 = 64 * 1024;
const FORWARD_TIMEOUT_MS: u32 = 10_000;

/// Keeps the lock until it is dropped. Dropping it, or the process ending, releases the lock.
pub struct InstanceGuard {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pipe: String,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Connect once to wake the listener blocked in ConnectNamedPipe; the thread sees `stop` and exits.
        if let Ok(client) = OpenOptions::new().read(true).write(true).open(&self.pipe) {
            drop(client);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(super) fn start(
    name: &str,
    on_second: impl Fn(Vec<String>) + Send + 'static,
) -> Result<InstanceGuard, AlreadyRunning> {
    let pipe = pipe_path(name);
    let wide: Vec<u16> = pipe.encode_utf16().chain(std::iter::once(0)).collect();
    let descriptor = crate::paths::win_acl::SecurityDescriptor::user_only("GA").map_err(|_| AlreadyRunning)?;
    let attributes = descriptor.attributes();
    // SAFETY: `wide` is a null-terminated UTF-16 string, `attributes` holds a live security descriptor and is
    // copied by the system before this call returns, and the returned handle is checked below.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR::from_raw(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            // `CallNamedPipe` only talks to pipes of messages.
            PIPE_TYPE_MESSAGE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            PIPE_BUFFER_BYTES,
            PIPE_BUFFER_BYTES,
            0,
            Some(&attributes as *const _),
        )
    };
    if handle.is_invalid() {
        // The pipe exists (another copy holds it) or could not be made; hand over our arguments if we can.
        forward(&pipe);
        return Err(AlreadyRunning);
    }
    drop(descriptor);
    // SAFETY: `handle` is a fresh, valid handle returned by `CreateNamedPipeW`; `OwnedHandle` takes ownership
    // and closes it when dropped.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    let file = File::from(owned);
    let stop = Arc::new(AtomicBool::new(false));
    let serve_stop = stop.clone();
    let thread = match thread::Builder::new()
        .name("aurestia-instance".into())
        .spawn(move || serve(file, serve_stop, on_second))
    {
        Ok(thread) => thread,
        Err(_) => return Err(AlreadyRunning),
    };
    Ok(InstanceGuard {
        stop,
        thread: Some(thread),
        pipe,
    })
}

fn serve(file: File, stop: Arc<AtomicBool>, on_second: impl Fn(Vec<String>)) {
    let handle = HANDLE(file.as_raw_handle());
    while !stop.load(Ordering::SeqCst) {
        // SAFETY: `handle` is a live pipe server handle owned by `file`; without an overlapped structure the call waits.
        let waited = unsafe { ConnectNamedPipe(handle, None) };
        // Somebody can have connected before this call. Then it says so with an error.
        let connected = waited.map_or_else(|error| error.code() == ERROR_PIPE_CONNECTED.to_hresult(), |()| true);
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let mut reader = &file;
        if connected && let Some(args) = read_frame(&mut reader) {
            on_second(args);
            let mut writer = &file;
            let _ = writer.write_all(&[ACK]);
            // Waits until the other copy has read it. Disconnecting throws away what is still in the pipe.
            let _ = file.sync_all();
        }
        // Also after an error: whoever came and left at once has to be let go before the next one can connect.
        // SAFETY: disconnects the currently connected client from this live pipe server handle.
        let _ = unsafe { DisconnectNamedPipe(handle) };
    }
}

fn forward(pipe: &str) -> bool {
    // The user has just started this copy, so it may let the running one bring its window to the front.
    // SAFETY: takes a constant and has no preconditions.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let wide: Vec<u16> = pipe.encode_utf16().chain(std::iter::once(0)).collect();
    let frame = encode_args(&current_args());
    let length = u32::try_from(frame.len()).unwrap_or(0);
    for _ in 0..20 {
        let mut reply = [0u8; 1];
        let mut read = 0u32;
        // SAFETY: the pipe name is null-terminated and all buffers stay live through the call.
        let ok = unsafe {
            CallNamedPipeW(
                PCWSTR::from_raw(wide.as_ptr()),
                Some(frame.as_ptr().cast::<c_void>()),
                length,
                Some(reply.as_mut_ptr().cast::<c_void>()),
                1,
                &mut read,
                FORWARD_TIMEOUT_MS,
            )
        };
        if ok.as_bool() {
            return true;
        }
        // SAFETY: `GetLastError` reads the calling thread's last error with no preconditions.
        if unsafe { GetLastError() } != ERROR_PIPE_BUSY {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

fn pipe_path(name: &str) -> String {
    format!("\\\\.\\pipe\\{}", safe_name(name))
}
