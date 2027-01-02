//! The window: the shell with every page, and a line for what the library is busy with.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::engine::{CloseAction, PlayStatus, SourceState, SystemWarning};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::nav::{Route, RouteKind};
use au_engine::compose::desktop::Desktop;
use au_platform::paths::location::{Place, Refusal};
use au_platform::zoom::Zoom;
use au_platform::{awake, hotkeys, tray};
use au_ui_kit::{Nav, Registry, Tokens, UiCx, follow, t};
use au_ui_shell::mini;
use au_ui_shell::settings::location as place;
use au_ui_shell::window::{Shell, Splash, zoom};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, AsyncApp, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Task, Window, div, text,
};

use super::options::Profile;

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

fn first_page(empty: bool, has_sources: bool, show_home: bool) -> RouteKind {
    match (empty, has_sources, show_home) {
        (true, false, _) => RouteKind::Onboarding,
        (true, true, _) => RouteKind::Sources,
        (false, _, true) => RouteKind::Home,
        (false, _, false) => RouteKind::Tracks,
    }
}

pub fn init(app: Arc<Desktop>, cx: &mut App) -> UiCx {
    au_ui_kit::init(cx);
    let database = app.clone();
    au_ui_shell::settings::backup::init(
        move |path| {
            let host = database.clone();
            let result = crate::run_on(
                database.runtime().as_ref(),
                async move { host.backup_database(path).await },
            );
            Box::pin(async move {
                result
                    .await
                    .map_err(|_| CoreError::new(ErrorCode::Internal, "database backup interrupted"))?
            })
        },
        cx,
    );
    #[cfg(windows)]
    mini::set_popup_frame(au_platform::tray::quiet_popup_frame, cx);
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    {
        let status = app.dictionaries.clone();
        let actions = status.clone();
        au_ui_shell::settings::dictionaries::init(
            status.local_ipadic(),
            move || status.status(),
            move |i, action| actions.request(i, action),
            cx,
        );
    }
    let packs = app.packs.clone();
    au_ui_kit::optional::init(app.packs.items(), move |key| packs.install(key), cx);
    let slices = app.engine.slices();
    let first = first_page(
        slices.library.borrow().tracks == 0,
        !slices.sources.borrow().sources.is_empty(),
        slices.settings.borrow().home_show_on_start(),
    );
    let ui = UiCx {
        engine: app.engine.clone(),
        nav: Nav::new(route(first), cx),
    };
    ui.share(cx);
    ui
}

/// Lets the user say where the files of an installed app are.
pub fn location(profile: Profile, again: Rc<Cell<bool>>, cx: &mut App) {
    let Some(location) = profile.location else { return };
    let Ok(now) = location.current() else { return };
    let (folder, decided) = (location.folder_of(&now), location.decided());
    let finder = location.clone();
    let look = move |picked: Option<PathBuf>, fresh: bool| {
        let offer = match picked {
            Some(folder) => finder.check(&folder, fresh),
            None => finder.check_usual(),
        };
        match offer {
            Ok(offer) => Ok(place::Target {
                folder: offer.folder,
                adopt: offer.adopt,
                size: finder.size(),
            }),
            Err(Refusal::Same) => Err(place::Refusal::Same),
            Err(Refusal::Inside) => Err(place::Refusal::Inside),
            Err(Refusal::Taken) => Err(place::Refusal::Taken),
            Err(Refusal::NotWritable) => Err(place::Refusal::NotWritable),
        }
    };
    let go = move |target: place::Target, cx: &mut App| {
        // Look again: the folder may have changed since it was shown.
        let offer = location.check(&target.folder, target.adopt);
        let Some(offer) = offer.ok().filter(|offer| offer.adopt == target.adopt) else {
            return false;
        };
        if location.plan(&offer).is_err() {
            return false;
        }
        again.set(true);
        cx.quit();
        true
    };
    place::init(
        place::Host {
            folder,
            usual: now == Place::Usual,
            decided,
            problem: profile.problem,
            look: Arc::new(look),
            go: Rc::new(go),
        },
        cx,
    );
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
        follow(&slices.settings, cx, |_: &mut Frame, settings, cx| {
            mini::sync_shortcuts(&settings, cx)
        });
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
        cx.observe_window_visibility(window, |frame: &mut Frame, visibility, _, cx| {
            frame.visible = visibility.is_visible();
            frame.keep_awake(cx);
        })
        .detach();
        cx.on_release(|frame: &mut Frame, _| {
            if frame.awake {
                awake::display(false);
            }
        })
        .detach();
        cx.observe(ui.nav.history(), |frame: &mut Frame, _, cx| frame.keep_awake(cx))
            .detach();
        // Only when it starts or stops: the position comes four times a second.
        let mut playback = slices.playback.clone();
        let mut before = playback.borrow_and_update().status;
        let watch = cx.spawn(async move |frame, cx| {
            while playback.changed().await.is_ok() {
                let status = playback.borrow_and_update().status;
                if status != before {
                    before = status;
                    if frame.update(cx, |frame: &mut Frame, cx| frame.keep_awake(cx)).is_err() {
                        break;
                    }
                }
            }
        });
        Frame {
            _playback: watch,
            visible: window.is_visible(),
            awake: false,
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
    // GPUI owns the event loop that also delivers settings changes. Claim the
    // native manager here before starting the standalone tray fallback.
    let registration = hotkeys::Registered::start(&engine)
        .and_then(|manager| manager.ok_or_else(|| CoreError::new(ErrorCode::Unsupported, "global shortcuts")))
        .map(Rc::new);
    let check = registration.clone();
    cx.update(|cx| {
        mini::connect_shortcuts(
            false,
            &engine.slices().settings.borrow(),
            hotkeys::defaults(),
            move |chord, others| check.as_ref().map_err(Clone::clone)?.check(chord, others),
            move |keys| match &registration {
                Ok(manager) => manager.apply(keys),
                Err(error) => vec![error.clone()],
            },
            cx,
        );
    });
    let mut extras =
        tray::Extras::start_with_covers(engine.clone(), app.runtime().clone(), labels, app.discord_covers()).ok()?;
    let report = extras.ready().await?;
    let available = report.tray;
    let _ = handle.update(cx, |_, window, cx| {
        mini::tray_ready(available, cx);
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
    /// Whether the display was asked to stay on.
    awake: bool,
    visible: bool,
    _playback: Task<()>,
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
    /// Nobody touches the mouse while watching the visualiser, or reading along.
    fn keep_awake(&mut self, cx: &App) {
        let watched = matches!(
            self.ui.nav.current(cx).kind,
            RouteKind::Visualizer | RouteKind::Lyrics | RouteKind::Player
        );
        let on = self.visible && watched && self.ui.engine.slices().playback.borrow().status == PlayStatus::Playing;
        if on != self.awake {
            self.awake = on;
            awake::display(on);
        }
    }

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
            cx.update(|cx| cx.set_global(au_ui_kit::Zoomed(zoom)));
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
            .text_base()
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
                    .child(text!(message)),
            );
        }
        frame.relative().children(self.splash.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_page_respects_existing_sources_and_the_lobby_preference() {
        assert_eq!(first_page(true, false, true), RouteKind::Onboarding);
        assert_eq!(first_page(true, true, true), RouteKind::Sources);
        assert_eq!(first_page(false, true, true), RouteKind::Home);
        assert_eq!(first_page(false, true, false), RouteKind::Tracks);
    }
}
