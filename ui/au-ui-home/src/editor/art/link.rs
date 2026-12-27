//! An explicit destination stays fixed while the user edits and checks the link.
use au_ui_kit::{
    Tokens,
    controls::{ButtonVariants as _, Disableable as _, button, field, field_state},
    t,
};
use gpui_kit::component::{
    WindowExt as _,
    dialog::{DialogEntrance, DialogId},
    input::{InputContentType, InputEvent, InputState},
};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, div, px, text,
};

use super::{Layer, Picture, Stage, import};

struct LinkEntry {
    stage: WeakEntity<Stage>,
    layer: Layer,
    dialog: Option<DialogId>,
    input: Entity<InputState>,
    error: Option<SharedString>,
    check: Option<Task<()>>,
    paste: Option<Task<()>>,
    _change: Subscription,
}

impl Stage {
    pub(in crate::editor) fn open_art_link(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.art.cancel_import();
        let stage = cx.weak_entity();
        let input = field_state(t!("editor.link-placeholder"), window, cx);
        let entry = cx.new(|cx: &mut Context<LinkEntry>| {
            let change = cx.subscribe(&input, |entry, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    // Neither an old clipboard read nor a checked URL can replace a newer edit.
                    entry.check = None;
                    entry.paste = None;
                    entry.error = None;
                    cx.notify();
                }
            });
            LinkEntry {
                stage,
                layer,
                dialog: None,
                input: input.clone(),
                error: None,
                check: None,
                paste: None,
                _change: change,
            }
        });
        let content = entry.clone();
        let id = window.open_dialog(cx, move |dialog, _, _| {
            let submit = content.clone();
            let dismiss = content.clone();
            dialog
                .title(match layer {
                    Layer::Background => t!("editor.background-link"),
                    Layer::Character => t!("editor.character-link"),
                })
                .centered()
                .entrance(DialogEntrance::None)
                .w(px(460.))
                .child(content.clone())
                .on_ok(move |_, window, cx| {
                    submit.update(cx, |entry, cx| entry.apply(window, cx));
                    false
                })
                .on_close(move |_, _, cx| dismiss.update(cx, |entry, _| entry.cancel()))
        });
        entry.update(cx, |entry, _| entry.dialog = Some(id));
        input.update(cx, |state, cx| state.focus(window, cx));
    }
}

impl LinkEntry {
    fn cancel(&mut self) {
        self.check = None;
        self.paste = None;
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = cx.read_from_clipboard_async();
        self.paste = Some(cx.spawn_in(window, async move |entry, cx| {
            let text = read.await.ok().flatten().and_then(|item| item.text());
            let _ = entry.update_in(cx, |entry, window, cx| {
                entry.paste = None;
                entry.input.update(cx, |input, cx| {
                    if let Some(text) = text.filter(|s| !s.trim().is_empty()) {
                        input.set_value(text.trim().to_owned(), window, cx);
                    } else {
                        entry.error = Some(t!("editor.link-empty"));
                    }
                    input.focus(window, cx);
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.check.is_some() || self.paste.is_some() {
            return;
        }
        let value = self.input.read(cx).value();
        let Some(link) = import::link(&value) else {
            self.error = Some(t!("editor.link-invalid"));
            self.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        };
        let Some(stage) = self.stage.upgrade() else { return };
        let answer = import::preview(&stage.read(cx).ui, link.to_owned());
        self.error = None;
        self.check = Some(cx.spawn_in(window, async move |entry, cx| {
            let result = answer.await;
            let _ = entry.update_in(cx, |entry, window, cx| {
                entry.check = None;
                match result {
                    Ok(found) => {
                        let _ = entry.stage.update(cx, |stage, cx| {
                            stage.place(Picture::Link(found.image_url), entry.layer, false, cx);
                        });
                        if let Some(id) = entry.dialog {
                            window.close_dialog_by_id(id, cx);
                        }
                    }
                    Err(message) => {
                        entry.error = Some(message);
                        entry.input.update(cx, |input, cx| input.focus(window, cx));
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }
}

impl Render for LinkEntry {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *Tokens::get(cx);
        let busy = self.check.is_some() || self.paste.is_some();
        let mut body = div()
            .debug_selector(|| "art-link-dialog".into())
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_1().min_w_0().child(
                            field(&self.input, t!("editor.link-placeholder"))
                                .id("art-link-input")
                                .content_type(InputContentType::Url)
                                .w_full(),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "art-link-paste".into()).child(
                            button("art-link-paste", t!("editor.link-paste"))
                                .disabled(busy)
                                .on_click(cx.listener(|entry, _, window, cx| entry.paste(window, cx))),
                        ),
                    ),
            );
        if let Some(message) = self
            .error
            .clone()
            .or_else(|| self.check.as_ref().map(|_| t!("editor.checking")))
        {
            body = body.child(
                div()
                    .id("art-link-status")
                    .role(Role::Status)
                    .aria_label(message.clone())
                    .text_color(if self.error.is_some() { t.danger } else { t.ink_muted })
                    .text_size(px(13.))
                    .child(text!(message)),
            );
        }
        body.child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(div().debug_selector(|| "art-link-cancel".into()).child(
                    button("art-link-cancel", t!("editor.link-cancel")).on_click(cx.listener(
                        |entry, _, window, cx| {
                            entry.cancel();
                            window.close_dialog(cx);
                        },
                    )),
                ))
                .child(
                    div().debug_selector(|| "art-link-apply".into()).child(
                        button("art-link-apply", t!("editor.link-apply"))
                            .primary()
                            .disabled(busy)
                            .on_click(cx.listener(|entry, _, window, cx| entry.apply(window, cx))),
                    ),
                ),
        )
    }
}
