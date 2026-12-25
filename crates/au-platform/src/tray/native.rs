//! Native handles must be created and released on their event thread.

use std::sync::Arc;

use au_contracts::engine::EngineApi;
use au_contracts::error::CoreError;
#[cfg(not(target_os = "macos"))]
use au_contracts::error::ErrorCode;
use tokio::sync::oneshot;
use tray_icon::TrayIcon;

use super::{Labels, Report, icon};
use crate::hotkeys::Registered;

pub(super) struct Native {
    _icon: Option<TrayIcon>,
    _keys: Option<Registered>,
}

impl Native {
    fn new(engine: Arc<dyn EngineApi>, labels: Labels, ready: oneshot::Sender<Report>) -> Self {
        let icon = icon(&engine, labels);
        let (keys, errors) = Registered::register(&engine);
        let _ = ready.send(Report {
            tray: icon.is_some(),
            errors,
        });
        Self {
            _icon: icon,
            _keys: keys,
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) type Guard = Native;

#[cfg(not(target_os = "macos"))]
pub(super) type Guard = oneshot::Receiver<Stop>;

#[cfg(not(target_os = "macos"))]
pub(super) struct Stop {
    #[cfg(windows)]
    thread: u32,
    #[cfg(unix)]
    _wake: std::sync::mpsc::Sender<()>,
}

pub(super) fn start(
    engine: Arc<dyn EngineApi>,
    labels: Labels,
    ready: oneshot::Sender<Report>,
) -> Result<Guard, CoreError> {
    #[cfg(target_os = "macos")]
    return Ok(Native::new(engine, labels, ready));

    #[cfg(not(target_os = "macos"))]
    {
        let (stop, guard) = oneshot::channel();
        let _thread = std::thread::Builder::new()
            .name("aurestia-tray".into())
            .spawn(move || {
                let _native = Native::new(engine, labels, ready);
                run(stop);
            })
            .map_err(|_| CoreError::new(ErrorCode::DeviceUnavailable, "cannot start tray event loop"))?;
        Ok(guard)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn run(stop: oneshot::Sender<Stop>) {
    // KSNI runs D-Bus itself, but both startup and shutdown can wait for the session bus.
    let (wake, wait) = std::sync::mpsc::channel();
    let _ = stop.send(Stop { _wake: wake });
    let _ = wait.recv();
}

#[cfg(windows)]
impl Drop for Stop {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};

        // SAFETY: the event thread owns a message queue before it publishes this id. No pointers are passed.
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(windows)]
fn run(stop: oneshot::Sender<Stop>) {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, TranslateMessage,
    };

    let mut message = MSG::default();
    // SAFETY: all operations run on the thread owning the native windows. The writable MSG lives for
    // the entire loop, and only messages returned by GetMessageW are dispatched.
    unsafe {
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let _ = stop.send(Stop {
            thread: GetCurrentThreadId(),
        });
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
