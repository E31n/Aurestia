//! Drawing a whole window larger or smaller, like a browser does.
//!
//! GPUI takes the scale of a window from the system. On Windows it learns about it by a message, and the same message
//! from us scales everything at once: text, distances and the places of the pointer.

use raw_window_handle::HasWindowHandle;

/// The window whose scale can be changed. It stays valid as long as the window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zoom {
    #[cfg(windows)]
    window: isize,
}

impl Zoom {
    /// `None` where the system offers no way.
    pub fn of(window: &impl HasWindowHandle) -> Option<Self> {
        #[cfg(windows)]
        if let raw_window_handle::RawWindowHandle::Win32(raw) = window.window_handle().ok()?.as_raw() {
            return Some(Self { window: raw.hwnd.get() });
        }
        #[cfg(not(windows))]
        let _ = window;
        None
    }

    /// What the system wants for the display the window is on.
    pub fn system_scale(self) -> f32 {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::HiDpi::GetDpiForWindow;

            // SAFETY: a window that is gone answers 0.
            let dpi = unsafe { GetDpiForWindow(HWND(self.window as *mut _)) };
            if dpi > 0 {
                return dpi as f32 / 96.0;
            }
        }
        1.0
    }

    /// Draws the window in this scale from now on. The window answers before this returns, so nobody may hold it.
    pub fn set(self, scale: f32) {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SendMessageW, WM_DPICHANGED};

            let hwnd = HWND(self.window as *mut _);
            let dpi = (scale * 96.0).round().clamp(24.0, 960.0) as usize;
            let mut place = RECT::default();
            // SAFETY: the rectangle outlives both calls, and a window that is gone fails the first one.
            unsafe {
                if GetWindowRect(hwnd, &mut place).is_ok() {
                    let place = LPARAM(&raw const place as isize);
                    SendMessageW(hwnd, WM_DPICHANGED, Some(WPARAM(dpi | dpi << 16)), Some(place));
                }
            }
        }
        #[cfg(not(windows))]
        let _ = scale;
    }
}
