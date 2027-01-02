//! A word to the user when the app cannot even open its window.

/// Waits until the user has read it. Without a window system the text goes to the terminal.
pub fn show(text: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MessageBoxW};
        use windows::core::{HSTRING, w};
        // SAFETY: both texts live until the call returns, and it needs no owner window.
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(text),
                w!("Aurestia"),
                MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
            )
        };
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}
