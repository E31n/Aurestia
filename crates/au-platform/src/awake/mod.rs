//! Keeping the display on while there is something to look at.

/// Asks the system not to turn off the display, or lets it again. Call it from the main thread: Windows ties the wish to
/// the thread, and it ends with the program. Other systems do as they like so far.
pub fn display(on: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, SetThreadExecutionState};

        let wish = if on {
            ES_CONTINUOUS | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        // SAFETY: it takes flags and nothing else.
        let _ = unsafe { SetThreadExecutionState(wish) };
    }
    #[cfg(not(windows))]
    let _ = on;
}
