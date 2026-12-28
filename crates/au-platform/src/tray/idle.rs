//! Give back free heap pages after the main window's graphics have retired.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::SystemServices::{
    HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};

// Large renderer allocations can outlive the last frame by several seconds.
// Coalesce repeated closes, and cancel a pending trim on restore.
static PENDING: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);
const QUIET: Duration = Duration::from_secs(7);

static LIGHTWEIGHT: AtomicBool = AtomicBool::new(false);
const TRIM_AFTER: Duration = Duration::from_secs(30);

pub(super) fn configure(enabled: bool) {
    LIGHTWEIGHT.store(enabled, Ordering::Relaxed);
}

fn hidden(handle: usize) -> bool {
    let hwnd = HWND(handle as *mut _);
    // SAFETY: Only query visibility. Windows validates the handle, which
    // may have expired while the timer was asleep.
    unsafe { IsWindow(Some(hwnd)).as_bool() && !IsWindowVisible(hwnd).as_bool() }
}

pub(super) fn visibility(hwnd: HWND, show: bool) {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    // Dropping the old sender wakes any waiting worker immediately.
    *pending = None;
    if show {
        return;
    }
    let handle = hwnd.0 as usize;
    let lightweight = LIGHTWEIGHT.load(Ordering::Relaxed);
    let (cancel, wait) = mpsc::channel();
    if std::thread::Builder::new()
        .name("tray-heap".into())
        .spawn(move || {
            if !matches!(wait.recv_timeout(QUIET), Err(mpsc::RecvTimeoutError::Timeout)) || !hidden(handle) {
                return;
            }
            retire();
            if lightweight
                && matches!(
                    wait.recv_timeout(TRIM_AFTER - QUIET),
                    Err(mpsc::RecvTimeoutError::Timeout)
                )
                && hidden(handle)
            {
                // A one-time request for this process only. This changes residency,
                // not committed bytes. No cap or periodic evictions during playback.
                // SAFETY: GetCurrentProcess always returns a valid pseudo-handle.
                if let Err(error) = unsafe { EmptyWorkingSet(GetCurrentProcess()) } {
                    tracing::debug!(%error, "Windows declined a tray working-set trim");
                }
            }
        })
        .is_ok()
    {
        *pending = Some(cancel);
    }
}

fn retire() {
    let info = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
        Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
        Flags: 0,
    };
    // SAFETY: NULL selects this process's heaps. The versioned options live
    // through the synchronous call. Only unused heap allocations are reclaimed.
    unsafe {
        let _ = HeapSetInformation(
            None,
            HeapOptimizeResources,
            Some(std::ptr::from_ref(&info).cast()),
            std::mem::size_of_val(&info),
        );
    }
}
