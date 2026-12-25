//! The window: the shell with every page, and a line for what the library is busy with.

use std::sync::Arc;

use au_contracts::engine::{CloseAction, SourceState, SystemWarning};
use au_contracts::nav::{Route, RouteKind};
use au_engine::compose::desktop::Desktop;
use au_platform::zoom::Zoom;
use au_platform::{hotkeys, tray};
use au_ui_kit::{Nav, Registry, Tokens, UiCx, follow, t};
use au_ui_shell::mini;
use au_ui_shell::window::{Shell, Splash, Zoomed, zoom};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, AsyncApp, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, px, text,
};

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

pub fn init(app: Arc<Desktop>, cx: &mut App) -> UiCx {
    au_ui_kit::init(cx);
    let first = if app.engine.slices().library.borrow().tracks == 0 {
        RouteKind::Sources
    } else {
        RouteKind::Home
    };
    let ui = UiCx {
        engine: app.engine.clone(),
        nav: Nav::new(route(first), cx),
    };
    ui.share(cx);
    ui
}

pub fn content(ui: UiCx, app: Arc<Desktop>, window: &mut Window, cx: &mut App) -> Entity<Frame> {
    let mut registry = Registry::default();
    au_ui_kit::register(&mut registry);
    mini::desktop(&mut registry);
    au_ui_shell::register(&mut registry);
    au_ui_library::register(&mut registry);
    au_ui_player::register(&mut registry);
    au_ui_home::register(&mut registry);

    let shell = cx.new(|_| Shell::new(ui.clone(), registry));
    let splash = cx.new(|cx| Splash::new(ui.clone(), cx));
    cx.new(|cx| {
        let slices = ui.engine.slices();
        follow(&slices.system, cx, |_: &mut Frame, _, _| {});
        follow(&slices.sources, cx, |_: &mut Frame, _, _| {});
        follow(&slices.settings, cx, |_: &mut Frame, _, _| {});
        // Another display has another scale, and the zoom comes on top of it.
        cx.observe_window_bounds(window, |_: &mut Frame, _, cx| cx.notify())
            .detach();
        cx.observe_window_activation(window, move |_: &mut Frame, window, _| {
            if window.is_window_active() {
                app.focused();
            }
        })
        .detach();
        cx.observe(&splash, |frame: &mut Frame, splash, cx| {
            if splash.read(cx).done() {
                frame.splash = None;
            }
        })
        .detach();
        Frame {
            ui,
            shell,
            splash: Some(splash),
            asked: None,
        }
    })
}

pub async fn extras(handle: AnyWindowHandle, app: &Desktop, cx: &mut AsyncApp) -> Option<tray::Extras> {
    let labels = tray::Labels {
        open: t!("mini.open").to_string(),
        previous: t!("shell.previous").to_string(),
        toggle: t!("shell.play-pause").to_string(),
        next: t!("shell.next").to_string(),
        mini: t!("mini.title").to_string(),
        quit: t!("mini.quit").to_string(),
    };
    let engine = app.engine.clone();
    let mut extras = match tray::Extras::start_on(engine.clone(), app.runtime().clone(), labels) {
        Ok(extras) => extras,
        Err(error) => {
            cx.update(|cx| mini::report(false, vec![error], Default::default(), cx));
            return None;
        }
    };
    let report = extras.ready().await?;
    let available = report.tray;
    let _ = handle.update(cx, |_, window, cx| {
        mini::report(available, report.errors, hotkeys::bindings(engine.as_ref()), cx);
        window.on_window_should_close(cx, move |window, cx| {
            let choice = tray::on_close(&engine.slices().settings.borrow(), available);
            match choice {
                CloseAction::Ask => mini::ask(engine.clone(), hide, window, cx),
                CloseAction::Tray => hide(window),
                _ => return true,
            }
            false
        });
    });
    Some(extras)
}

fn hide(window: &Window) {
    if !tray::visible(window, false) {
        window.minimize_window();
    }
}

pub struct Frame {
    ui: UiCx,
    shell: Entity<Shell>,
    /// Over everything until the first page is there.
    splash: Option<Entity<Splash>>,
    /// The scale the window was asked for last. Asking again would not help.
    asked: Option<f32>,
}

fn progress(ui: &UiCx) -> Option<SharedString> {
    ui.engine
        .slices()
        .sources
        .borrow()
        .sources
        .iter()
        .find_map(|source| match source.state {
            SourceState::Syncing { done: 0, total: None } => Some(t!("desktop.scanning")),
            SourceState::Syncing {
                done,
                total: Some(total),
            } => Some(t!("desktop.progress", done = done, total = total)),
            SourceState::Syncing { done, .. } => Some(t!("desktop.scanned", done = done)),
            _ => None,
        })
}

impl Frame {
    fn scale(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(handle) = Zoom::of(window) else { return };
        let zoom = zoom(&self.ui);
        let scale = handle.system_scale() * zoom;
        if (window.scale_factor() - scale).abs() < 0.02 {
            self.asked = None;
            return;
        }
        if self.asked.replace(scale) == Some(scale) {
            return;
        }
        // The window answers at once, so nothing of the app may be borrowed then.
        cx.spawn(async move |_, cx| {
            cx.update(|cx| cx.set_global(Zoomed(zoom)));
            handle.set(scale);
        })
        .detach();
    }
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale(window, cx);
        let tokens = *Tokens::get(cx);
        let mut frame = div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().w_full().child(self.shell.clone()));
        // The status stays visible on every page without covering transport buttons or stealing focus.
        let system = self.ui.engine.slices().system.borrow();
        let warning = system.warnings.iter().find_map(|warning| match warning {
            SystemWarning::PartFailed { name } if name == "database" => Some(t!("desktop.unavailable")),
            SystemWarning::DatabaseRestored { .. } => Some(t!("desktop.restored")),
            SystemWarning::DatabaseRebuilt => Some(t!("desktop.rebuilt")),
            _ => None,
        });
        for message in [warning, progress(&self.ui)].into_iter().flatten() {
            frame = frame.child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .px_4()
                    .py_2()
                    .bg(tokens.surface_raised)
                    .text_color(tokens.ink)
                    .text_size(px(14.0))
                    .child(text!(message)),
            );
        }
        frame.relative().children(self.splash.clone())
    }
}
