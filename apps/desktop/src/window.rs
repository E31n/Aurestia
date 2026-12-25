//! The registered shell and the temporary folder chooser for the first release.

use std::path::Path;
use std::sync::Arc;

use au_contracts::engine::{Intent, SourceIntent, SourceState, SystemWarning};
use au_contracts::ids::SourceId;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_engine::compose::desktop::Desktop;
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, button};
use au_ui_kit::{Nav, Registry, Tokens, UiCx, follow, t};
use au_ui_shell::window::Shell;
use gpui_kit::{
    AnyView, App, AppContext, ClickEvent, Context, Entity, FontWeight, IntoElement, ParentElement,
    PathPromptOptions, Render, SharedString, Styled, Window, div, px, text,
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
        RouteKind::Tracks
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
    au_ui_shell::register(&mut registry);
    au_ui_library::register(&mut registry);
    au_ui_player::register(&mut registry);
    au_ui_home::register(&mut registry);
    registry.view(RouteKind::Sources, folders);

    let shell = cx.new(|_| Shell::new(ui.clone(), registry));
    cx.new(|cx| {
        let slices = ui.engine.slices();
        follow(&slices.system, cx, |_: &mut Frame, _, _| {});
        follow(&slices.sources, cx, |_: &mut Frame, _, _| {});
        follow(&slices.library, cx, |frame: &mut Frame, library, cx| {
            if frame.empty && library.tracks > 0 && frame.ui.nav.current(cx).kind == RouteKind::Sources {
                frame.ui.nav.go(route(RouteKind::Tracks), cx);
            }
            frame.empty = library.tracks == 0;
        });
        let empty = slices.library.borrow().tracks == 0;
        cx.observe_window_activation(window, move |_: &mut Frame, window, _| {
            if window.is_window_active() {
                app.focused();
            }
        })
        .detach();
        Frame { ui, shell, empty }
    })
}

pub struct Frame {
    ui: UiCx,
    shell: Entity<Shell>,
    empty: bool,
}

fn database_unavailable(ui: &UiCx) -> bool {
    ui.engine
        .slices()
        .system
        .borrow()
        .warnings
        .iter()
        .any(|warning| matches!(warning, SystemWarning::PartFailed { name } if name == "database"))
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

impl Render for Frame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        frame
    }
}

fn folders(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        follow(&ui.engine.slices().sources, cx, |_: &mut Folders, _, _| {});
        Folders {
            ui,
            busy: false,
            message: None,
        }
    })
    .into()
}

fn add_folder(path: &Path) -> Intent {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    Intent::Source(SourceIntent::Add {
        config: SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: name.into_owned(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({ "roots": [{ "id": "root", "path": path.to_string_lossy() }] }),
        },
        secret: None,
    })
}

struct Folders {
    ui: UiCx,
    busy: bool,
    message: Option<SharedString>,
}

impl Folders {
    fn choose(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.message = None;
        cx.notify();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(t!("desktop.choose")),
        });
        let engine = self.ui.engine.clone();
        cx.spawn(async move |view, cx| {
            let message = match picker.await {
                Ok(Ok(Some(paths))) => {
                    for path in paths {
                        engine.dispatch(add_folder(&path));
                    }
                    None
                }
                Ok(Ok(None)) => None,
                _ => Some(t!("desktop.picker-failed")),
            };
            let _ = view.update(cx, |page, cx| page.finish(message, cx));
        })
        .detach();
    }

    fn finish(&mut self, message: Option<SharedString>, cx: &mut Context<Self>) {
        self.busy = false;
        self.message = message;
        cx.notify();
    }
}

impl Render for Folders {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let mut page = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(t!("desktop.title"))),
            )
            .child(div().text_color(tokens.ink_muted).child(text!(t!("desktop.help"))))
            .child(
                button("choose-folder", t!("desktop.choose"))
                    .primary()
                    .disabled(self.busy || database_unavailable(&self.ui) || progress(&self.ui).is_some())
                    .on_click(cx.listener(Self::choose)),
            );
        if let Some(message) = &self.message {
            page = page.child(div().text_color(tokens.ink_muted).child(text!(message.clone())));
        }
        page
    }
}
