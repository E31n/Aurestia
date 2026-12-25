//! Rows on Network and privacy that only say what a service is doing.

use au_contracts::nav::Route;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestSupportExt as _, Window, div, px, text,
};

#[derive(Clone, Copy)]
enum NoteKind {
    Source,
    Relay,
    Assets,
}

struct NoteView {
    ui: UiCx,
    kind: NoteKind,
}

fn view(kind: NoteKind, ui: UiCx, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        follow(&ui.engine.slices().settings, cx, |_: &mut NoteView, _, cx| cx.notify());
        NoteView { ui, kind }
    })
    .into()
}

pub(super) fn sources(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    view(NoteKind::Source, ui, cx)
}

pub(super) fn relay(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    view(NoteKind::Relay, ui, cx)
}

pub(super) fn assets(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    view(NoteKind::Assets, ui, cx)
}

impl Render for NoteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let settings = self.ui.engine.slices().settings.borrow().clone();
        let offline = settings.privacy_offline_only();
        let (id, note, blocked) = match self.kind {
            NoteKind::Source => ("service-source", t!("settings.privacy.status-allowed"), false),
            NoteKind::Relay => {
                let note = if offline {
                    t!("settings.privacy.status-blocked")
                } else if settings.connect_relay().is_empty() {
                    t!("settings.privacy.relay-unset")
                } else {
                    t!("settings.privacy.relay-set")
                };
                ("service-relay", note, offline)
            }
            NoteKind::Assets => {
                let note = if offline {
                    t!("settings.privacy.status-blocked")
                } else {
                    t!("settings.privacy.assets-state")
                };
                ("service-assets", note, offline)
            }
        };
        div()
            .id(id)
            .flex()
            .items_center()
            .text_size(px(12.0))
            .text_color(tokens.ink_muted)
            .opacity(if blocked { 0.5 } else { 1.0 })
            .child(text!(note))
            .test_support()
            .a11y_disabled(blocked)
    }
}
