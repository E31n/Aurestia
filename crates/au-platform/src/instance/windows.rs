//! A named pipe only the current user can open.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree,
};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, GetSecurityInfo, SE_FILE_OBJECT};
use windows::Win32::Security::{OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_ANONYMOUS};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT, PeekNamedPipe,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{PCWSTR, PWSTR};

use super::{ACK, forward, read_frame, safe_name};
use crate::paths::win_acl::{SecurityDescriptor, current_user_sid};

const PIPE_BUFFER_BYTES: u32 = 64 * 1024;

/// Keeps the lock until it is dropped. Dropping it, or the process ending, releases the lock.
pub struct InstanceGuard {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pipe: String,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the listener blocked in ConnectNamedPipe.
        let _ = connect(&self.pipe);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(super) fn start(
    name: &str,
    args: &[OsString],
    on_second: impl Fn(Vec<OsString>) + Send + 'static,
) -> io::Result<Option<InstanceGuard>> {
    let sid = current_user_sid().map_err(|_| io::ErrorKind::PermissionDenied)?;
    let pipe = format!(r"\\.\pipe\{}-{sid}", safe_name(name));
    let wide: Vec<u16> = pipe.encode_utf16().chain(std::iter::once(0)).collect();
    let descriptor = SecurityDescriptor::user_only("GA").map_err(|_| io::ErrorKind::PermissionDenied)?;
    let attributes = descriptor.attributes();
    let deadline = Instant::now() + Duration::from_secs(5);
    let file = loop {
        // SAFETY: wide is nul-terminated and the security descriptor lives through the call.
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR::from_raw(wide.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS | PIPE_WAIT,
                1,
                PIPE_BUFFER_BYTES,
                PIPE_BUFFER_BYTES,
                0,
                Some(&attributes),
            )
        };
        if !handle.is_invalid() {
            // SAFETY: this is a new, valid pipe handle. The file takes sole ownership.
            break File::from(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        }
        let error = io::Error::last_os_error();
        if !is_busy(&error) && error.raw_os_error() != Some(ERROR_ACCESS_DENIED.0 as i32) {
            return Err(error);
        }
        match connect(&pipe) {
            Ok(mut client) => {
                allow_foreground(&client, &sid)?;
                forward(&mut client, args)?;
                return Ok(None);
            }
            // Another launch is in flight, or the server exited between creation and open.
            // Retry only before sending anything so a lost ACK never duplicates a play request.
            Err(e) if (is_busy(&e) || e.kind() == io::ErrorKind::NotFound) && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error),
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let serve_stop = stop.clone();
    let thread = thread::Builder::new()
        .name("aurestia-instance".into())
        .spawn(move || serve(file, serve_stop, on_second))?;
    Ok(Some(InstanceGuard {
        stop,
        thread: Some(thread),
        pipe,
    }))
}

fn is_busy(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32)
}

fn connect(pipe: &str) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_ANONYMOUS.0)
        .open(pipe)
}

fn allow_foreground(client: &File, sid: &str) -> io::Result<()> {
    // Another account could have created a pipe with our name. Check its owner before
    // sending any filenames or giving its process permission to bring a window forward.
    let handle = HANDLE(client.as_raw_handle());
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: handle remains open and both out pointers are live.
    unsafe {
        GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut descriptor),
        )
        .ok()?;
    }
    let mut text = PWSTR::null();
    // SAFETY: owner points into the live descriptor. Both allocations are freed with LocalFree.
    let same_user = unsafe {
        let converted = ConvertSidToStringSidW(owner, &mut text);
        LocalFree(Some(HLOCAL(descriptor.0)));
        converted?;
        let matches = text.as_wide().iter().copied().eq(sid.encode_utf16());
        LocalFree(Some(HLOCAL(text.as_ptr().cast())));
        matches
    };
    if !same_user {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut pid = 0;
    // SAFETY: handle is the connected client and pid is writable. Focus permission is best effort.
    unsafe {
        GetNamedPipeServerProcessId(handle, &mut pid)?;
        let _ = AllowSetForegroundWindow(pid);
    }
    Ok(())
}

/// Only read bytes already waiting on this connection. A stalled second
/// process must not hold the single listener open indefinitely.
struct Incoming<'a> {
    file: &'a File,
    stop: &'a AtomicBool,
    deadline: Instant,
}

impl Read for Incoming<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while !self.stop.load(Ordering::SeqCst) && Instant::now() < self.deadline {
            let mut available = 0;
            // SAFETY: the listener owns the only reader, the handle is live,
            // and the output count is valid for this call.
            unsafe {
                PeekNamedPipe(
                    HANDLE(self.file.as_raw_handle()),
                    None,
                    0,
                    None,
                    Some(&mut available),
                    None,
                )?;
            }
            if available != 0 {
                let count = buf.len().min(available as usize);
                return self.file.read(&mut buf[..count]);
            }
            thread::sleep(Duration::from_millis(5));
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}

fn serve(file: File, stop: Arc<AtomicBool>, on_second: impl Fn(Vec<OsString>)) {
    let handle = HANDLE(file.as_raw_handle());
    while !stop.load(Ordering::SeqCst) {
        // SAFETY: handle is a live synchronous pipe server owned by file.
        let waited = unsafe { ConnectNamedPipe(handle, None) };
        let connected = waited.map_or_else(|error| error.code() == ERROR_PIPE_CONNECTED.to_hresult(), |()| true);
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let mut reader = Incoming {
            file: &file,
            stop: &stop,
            deadline: Instant::now() + Duration::from_secs(2),
        };
        if connected && let Some(args) = read_frame(&mut reader) {
            on_second(args);
            let mut writer = &file;
            if writer.write_all(&[ACK]).is_ok() {
                // The client closes after reading the acknowledgement. Wait for
                // that close with the same deadline instead of blocking in flush.
                let _ = reader.read(&mut [0]);
            }
        }
        // SAFETY: disconnects the currently connected client from this live pipe server handle.
        let _ = unsafe { DisconnectNamedPipe(handle) };
    }
}

#[test]
fn a_stalled_client_cannot_block_handoff_or_shutdown() {
    let name = format!("aurestia-stalled-{}", std::process::id());
    let (send, receive) = std::sync::mpsc::channel();
    let guard = start(&name, &[], move |args| send.send(args).unwrap())
        .unwrap()
        .unwrap();
    let mut stalled = connect(&guard.pipe).unwrap();
    stalled.write_all(&[1]).unwrap();
    assert!(start(&name, &[], |_| {}).unwrap().is_none());
    assert!(receive.recv_timeout(Duration::from_secs(1)).unwrap().is_empty());
    drop(stalled);
    let deadline = Instant::now() + Duration::from_secs(1);
    let _idle = loop {
        match connect(&guard.pipe) {
            Ok(file) => break file,
            Err(e) if is_busy(&e) && Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            Err(e) => panic!("{e}"),
        }
    };
    drop(guard);
    assert!(Instant::now() < deadline);
}
