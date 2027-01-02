//! Where the app keeps its files. The desktop host looks at folders and moves the files while the app starts again.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::nav::Route;
use au_ui_kit::controls::{ButtonVariants as _, button};
use au_ui_kit::{IconName, Tokens, UiCx, t, type_size};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, EventEmitter, FontWeight, Global, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Window, div, px, text,
};

/// Why a folder cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Same,
    Inside,
    Taken,
    NotWritable,
}

/// A folder that can be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub folder: PathBuf,
    /// The library that an earlier Aurestia has left there will be used, and nothing moves.
    pub adopt: bool,
    /// Bytes that have to move.
    pub size: u64,
}

/// Looks at a folder, or at the usual one. The flag says that this app has no library yet.
type Look = dyn Fn(Option<PathBuf>, bool) -> Result<Target, Refusal> + Send + Sync;
/// Keeps the choice and starts the app again. It fails when the choice cannot be kept.
type Go = dyn Fn(Target, &mut App) -> bool;

#[derive(Clone)]
pub struct Host {
    pub folder: PathBuf,
    /// It is the folder where the system expects the files.
    pub usual: bool,
    /// The user has chosen one before.
    pub decided: bool,
    /// Why the last move did not work.
    pub problem: Option<String>,
    pub look: Arc<Look>,
    pub go: Rc<Go>,
}

impl Global for Host {}

pub fn init(host: Host, cx: &mut App) {
    cx.set_global(host);
}

pub(super) fn available(cx: &App) -> bool {
    cx.has_global::<Host>()
}

/// Whether the first start should ask.
pub(crate) fn undecided(cx: &App) -> bool {
    cx.try_global::<Host>().is_some_and(|host| !host.decided)
}

pub(super) fn row(_: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    place(false, cx).into()
}

pub(crate) fn place(first: bool, cx: &mut App) -> Entity<Place> {
    cx.new(|cx| Place {
        host: cx.global::<Host>().clone(),
        first,
        state: State::Idle,
    })
}

enum State {
    Idle,
    Looking,
    Found(Target),
    Failed(SharedString),
}

/// The first start goes on with the folder that is used now.
pub(crate) struct Stay;

pub(crate) struct Place {
    host: Host,
    first: bool,
    state: State,
}

impl EventEmitter<Stay> for Place {}

fn size(bytes: u64) -> String {
    let mega = bytes as f64 / 1_000_000.;
    if mega >= 1000. {
        format!("{:.1} GB", mega / 1000.)
    } else {
        format!("{:.0} MB", mega.max(1.))
    }
}

impl Place {
    fn set(&mut self, state: State, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    fn look(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.set(State::Looking, cx);
        let (look, first) = (self.host.look.clone(), self.first);
        // Counting the bytes of a large library takes a while.
        let work = cx.background_executor().spawn(async move { look(folder, first) });
        cx.spawn(async move |view, cx| {
            let state = match work.await {
                Ok(target) => State::Found(target),
                Err(Refusal::Same) => State::Idle,
                Err(Refusal::Inside) => State::Failed(t!("settings.location-inside")),
                Err(Refusal::Taken) => State::Failed(t!("settings.location-taken")),
                Err(Refusal::NotWritable) => State::Failed(t!("settings.location-not-writable")),
            };
            let _ = view.update(cx, |view, cx| view.set(state, cx));
        })
        .detach();
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("settings.location-choose")),
        });
        cx.spawn(async move |view, cx| {
            let picked = picker.await;
            let _ = view.update(cx, |view, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        view.look(Some(path), cx);
                    }
                }
                Ok(Ok(None)) => {}
                _ => view.set(State::Failed(t!("settings.backup-picker-error")), cx),
            });
        })
        .detach();
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        if let State::Found(target) = std::mem::replace(&mut self.state, State::Idle) {
            let go = self.host.go.clone();
            if !go(target, cx) {
                self.state = State::Failed(t!("settings.location-not-writable"));
            }
            cx.notify();
        }
    }
}

impl Render for Place {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let target = match &self.state {
            State::Found(target) => Some(target.clone()),
            _ => None,
        };
        let folder = target.as_ref().map_or(&self.host.folder, |target| &target.folder);
        let muted = |message: SharedString| div().text_color(tokens.ink_muted).child(text!(message));
        let danger = |message: SharedString| div().text_color(tokens.danger).child(text!(message));
        let mut body = v_flex()
            .w_full()
            .gap_3()
            .text_size(type_size(13.))
            .text_color(tokens.ink)
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded(px(12.))
                    .bg(tokens.surface_raised)
                    .child(Icon::new(IconName::Folder).text_color(tokens.accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .child(text!(folder.display().to_string())),
                    ),
            );
        if let Some(problem) = &self.host.problem
            && target.is_none()
        {
            body = body.child(danger(t!("settings.location-problem", reason = problem.as_str())));
        }
        let mut actions = h_flex().flex_wrap().gap_2();
        if let Some(target) = target {
            body = body.child(muted(if target.adopt {
                t!("settings.location-adopt")
            } else if self.first {
                t!("settings.location-restart")
            } else {
                t!("settings.location-move", size = size(target.size))
            }));
            actions = actions
                .child(
                    button("location-cancel", t!("settings.backup-cancel"))
                        .ghost()
                        .on_click(cx.listener(|view, _, _, cx| view.set(State::Idle, cx))),
                )
                .child(
                    button("location-go", t!("settings.location-go"))
                        .primary()
                        .on_click(cx.listener(|view, _, _, cx| view.go(cx))),
                );
        } else {
            body = match &self.state {
                State::Looking => body.child(muted(t!("settings.backup-working"))),
                State::Failed(message) => body.child(danger(message.clone())),
                _ => body,
            };
            actions = actions.child(
                button("location-choose", t!("settings.location-choose"))
                    .on_click(cx.listener(|view, _, _, cx| view.choose(cx))),
            );
            if !self.host.usual && !self.first {
                actions = actions.child(
                    button("location-usual", t!("settings.location-usual"))
                        .ghost()
                        .on_click(cx.listener(|view, _, _, cx| view.look(None, cx))),
                );
            }
            if self.first {
                actions = actions.child(
                    button("location-stay", t!("settings.location-stay"))
                        .primary()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Stay))),
                );
            }
        }
        body.child(actions)
    }
}
