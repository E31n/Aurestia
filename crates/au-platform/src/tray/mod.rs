//! Desktop extras. The icon and shortcuts belong to one event loop for the lifetime of the app.

#[cfg(windows)]
mod idle;
mod listener;
mod native;

use std::sync::Arc;

use au_contracts::engine::{CloseAction, EngineApi, HomeIntent, Intent, SettingsSlice};
use au_contracts::error::CoreError;
use au_contracts::home::Action;
use au_contracts::rt::{Runtime, TaskHandle};
use raw_window_handle::HasWindowHandle;
use serde_json::json;
use tokio::sync::oneshot;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub use self::listener::listening;
use crate::discord;
use crate::runtime::TokioRuntime;

pub struct Labels {
    pub open: String,
    pub previous: String,
    pub toggle: String,
    pub next: String,
    pub mini: String,
    pub quit: String,
}

pub struct Report {
    pub tray: bool,
    pub errors: Vec<CoreError>,
}

pub struct Extras {
    _guard: native::Guard,
    _presence: TaskHandle,
    _engine: Arc<dyn EngineApi>,
    ready: oneshot::Receiver<Report>,
}

impl Extras {
    /// For hosts without a shared runtime or a localised menu.
    pub fn start(engine: Arc<dyn EngineApi>) -> Result<Self, CoreError> {
        Self::start_on(
            engine,
            TokioRuntime::new()?,
            Labels {
                open: "Aurestia".into(),
                previous: "⏮".into(),
                toggle: "⏯".into(),
                next: "⏭".into(),
                mini: "▣".into(),
                quit: "⏻".into(),
            },
        )
    }

    pub fn start_on(engine: Arc<dyn EngineApi>, rt: Arc<dyn Runtime>, labels: Labels) -> Result<Self, CoreError> {
        Self::start_with_covers(engine, rt, labels, discord::NoCovers)
    }

    pub fn start_with_covers(
        engine: Arc<dyn EngineApi>,
        rt: Arc<dyn Runtime>,
        labels: Labels,
        covers: impl discord::CoverUrl,
    ) -> Result<Self, CoreError> {
        let (send, ready) = oneshot::channel();
        let guard = native::start(engine.clone(), labels, send)?;
        Ok(Self {
            _guard: guard,
            _presence: discord::start_covers(engine.as_ref(), rt, covers),
            _engine: engine,
            ready,
        })
    }

    /// Await once after startup. A failed binding must not disable the other desktop features.
    pub async fn ready(&mut self) -> Option<Report> {
        (&mut self.ready).await.ok()
    }
}

pub fn on_close(settings: &SettingsSlice, available: bool) -> CloseAction {
    if available {
        #[cfg(windows)]
        idle::configure(settings.lightweight_tray());
        settings.desktop_close_action()
    } else {
        CloseAction::Quit
    }
}

pub fn dispatch(engine: &dyn EngineApi, action: Action) {
    engine.dispatch(Intent::Home(HomeIntent::Act { action }));
}

pub(crate) fn command(id: &str) -> Action {
    Action {
        args: json!({"id": id}),
        ..Action::new("app.command")
    }
}

fn icon(engine: &Arc<dyn EngineApi>, labels: Labels) -> Option<TrayIcon> {
    let menu = Menu::new();
    for (id, label) in [
        ("app.open", labels.open),
        ("previous", labels.previous),
        ("play-pause", labels.toggle),
        ("next", labels.next),
        ("mini-player", labels.mini),
        ("desktop-quit", labels.quit),
    ] {
        menu.append(&MenuItem::with_id(id, label, true, None)).ok()?;
    }

    // The logo, white on nothing.
    let rgba = include_bytes!("../../../../assets/brand/star-32.mask")
        .iter()
        .flat_map(|&cover| [255, 255, 255, cover])
        .collect();
    let icon = TrayIconBuilder::new()
        .with_icon(Icon::from_rgba(rgba, 32, 32).ok()?)
        .with_tooltip("Aurestia")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;
    let player = Arc::downgrade(engine);
    let _ = MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let Some(engine) = player.upgrade() else { return };
        let action = match event.id.0.as_str() {
            "app.open" => Action::new("app.open"),
            id @ ("previous" | "play-pause" | "next" | "mini-player" | "desktop-quit") => command(id),
            _ => return,
        };
        dispatch(engine.as_ref(), action);
    })));
    let player = Arc::downgrade(engine);
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) && let Some(engine) = player.upgrade()
        {
            dispatch(engine.as_ref(), Action::new("app.open"));
        }
    }));
    Some(icon)
}

/// Keep the mini player shadow-free and clip the window itself to its rounded face.
#[cfg(windows)]
pub fn quiet_popup_frame(window: &impl HasWindowHandle) {
    use raw_window_handle::RawWindowHandle;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(raw) = handle.as_raw()
    {
        let hwnd = HWND(raw.hwnd.get() as *mut _);
        let policy = DWMNCRP_DISABLED;
        // SAFETY: the borrowed HWND and the correctly sized, read-only policy are live for this call.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_POLICY,
                std::ptr::from_ref(&policy).cast(),
                std::mem::size_of_val(&policy) as u32,
            )
        };
        // A popup with non-client rendering disabled has no system corners.
        // Match the 10 logical pixel radius on each monitor. The region bounds
        // are relative to the window, including its non-client area.
        let mut rect = RECT::default();
        // SAFETY: hwnd stays borrowed throughout. Windows takes ownership of
        // the new region on success only. On failure it is ours to release.
        unsafe {
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return;
            }
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            if w <= 0 || h <= 0 {
                return;
            }
            let dpi = GetDpiForWindow(hwnd);
            let diameter = ((20 * if dpi == 0 { 96 } else { dpi } + 48) / 96) as i32;
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, diameter, diameter);
            if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
    }
}

/// Hide only the main window, leaving the mini player and the shell's request loop running.
/// Returns false on platforms where the host should use its own window manager.
pub fn visible(window: &impl HasWindowHandle, show: bool) -> bool {
    #[cfg(windows)]
    {
        use raw_window_handle::RawWindowHandle;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, ShowWindowAsync};

        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(raw) = handle.as_raw()
        {
            let hwnd = HWND(raw.hwnd.get() as *mut _);
            // SAFETY: the borrowed handle is live throughout this call. Only a show command is posted.
            let sent = unsafe { ShowWindowAsync(hwnd, if show { SW_SHOW } else { SW_HIDE }).as_bool() };
            if sent {
                idle::visibility(hwnd, show);
            }
            return sent;
        }
    }
    #[cfg(not(windows))]
    let _ = (window, show);
    false
}
