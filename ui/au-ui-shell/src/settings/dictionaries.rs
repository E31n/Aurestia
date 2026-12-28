//! Settings and the lyrics prompt share one operation, even across window changes.
use au_contracts::error::ErrorCode;
use au_contracts::library::DictionaryAction as Action;
use au_contracts::rt::BoxFut;
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, Sizable as _, button};
use au_ui_kit::loading::loading_line;
use au_ui_kit::motion::Category;
use au_ui_kit::sung_line::JapaneseDictionaryPrompt;
use au_ui_kit::{Tokens, t, type_size};
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, App, Context, FontWeight, Global, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div, px, text,
};

const OPTIONS: [(&str, &str); 2] = [("IPADIC", "10.5"), ("SudachiDict", "131.4")];

type Request = dyn Fn(usize, Action) -> BoxFut<'static, Result<(), ErrorCode>>;
struct Dictionaries {
    local_ipadic: bool,
    status: Box<dyn Fn() -> ([bool; 2], Option<usize>)>,
    request: Box<Request>,
    pending: Option<(usize, Action)>,
    error: Option<(usize, ErrorCode)>,
    revision: u64,
}
impl Global for Dictionaries {}

pub fn init(
    local_ipadic: bool,
    status: impl Fn() -> ([bool; 2], Option<usize>) + 'static,
    request: impl Fn(usize, Action) -> BoxFut<'static, Result<(), ErrorCode>> + 'static,
    cx: &mut App,
) {
    cx.set_global(Dictionaries {
        local_ipadic,
        status: Box::new(status),
        request: Box::new(request),
        pending: None,
        error: None,
        revision: 0,
    });
    cx.set_global(JapaneseDictionaryPrompt(lyrics_prompt));
}

pub(super) fn available(cx: &App) -> bool {
    cx.try_global::<Dictionaries>().is_some()
}

fn run(i: usize, action: Action, use_after_install: bool, cx: &mut App) {
    let state = cx.global_mut::<Dictionaries>();
    if action == Action::Cancel {
        if state.pending != Some((i, Action::Install)) {
            return;
        }
    } else if state.pending.is_some() {
        return;
    }
    state.error = None;
    state.revision += 1;
    let revision = state.revision;
    state.pending = Some((i, action));
    let future = (state.request)(i, action);
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        let result = future.await;
        cx.update(|cx| {
            let state = cx.global_mut::<Dictionaries>();
            if state.revision != revision {
                return;
            }
            state.pending = None;
            state.error = result.err().map(|code| (i, code));
            // Only this explicit two-step choice may activate a new install.
            // A late completion after cancellation must never send Use.
            if action == Action::Install && use_after_install && state.error.is_none() && (state.status)().0[i] {
                run(i, Action::Use, false, cx);
            } else {
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

impl Dictionaries {
    fn local(&self, i: usize) -> bool {
        i == 0 && self.local_ipadic
    }

    fn progress(&self, i: usize) -> Option<SharedString> {
        let (index, action) = self.pending?;
        if index != i {
            return None;
        }
        Some(match action {
            Action::Install if self.local(i) => t!("settings.dictionary-installing"),
            Action::Install => t!("settings.dictionary-downloading"),
            Action::Use => t!("settings.dictionary-activating"),
            Action::Remove => t!("settings.dictionary-removing"),
            Action::TurnOff => t!("settings.dictionary-stopping"),
            Action::Cancel => t!("settings.dictionary-cancelling"),
        })
    }

    fn action(&self, i: usize, action: Action, label: SharedString) -> Button {
        button(SharedString::from(format!("dictionary-{i}-{action:?}")), label)
            .disabled(self.pending.is_some() && action != Action::Cancel)
            .on_click(move |_, _, cx| run(i, action, false, cx))
    }

    fn use_button(&self, i: usize, installed: bool) -> Button {
        if installed {
            return self.action(i, Action::Use, t!("settings.dictionary-use")).primary();
        }
        let label = if self.local(i) {
            t!("settings.dictionary-install-use")
        } else {
            t!("settings.dictionary-download-use")
        };
        button(SharedString::from(format!("dictionary-{i}-install-use")), label)
            .primary()
            .disabled(self.pending.is_some())
            .on_click(move |_, _, cx| run(i, Action::Install, true, cx))
    }

    fn actions(&self, i: usize, installed: bool, active: bool, compact: bool) -> impl IntoElement + use<> {
        let mut actions = div().min_w_0().flex().flex_wrap().items_center().gap_2();
        if self.pending == Some((i, Action::Install)) {
            return actions.child(self.action(i, Action::Cancel, t!("settings.dictionary-cancel")));
        }
        if self.pending.is_some_and(|(index, _)| index == i) {
            return actions;
        }
        if !compact {
            let secondary = if installed {
                self.action(i, Action::Remove, t!("settings.dictionary-remove"))
            } else if self.local(i) {
                self.action(i, Action::Install, t!("settings.dictionary-local"))
            } else {
                self.action(i, Action::Install, t!("settings.dictionary-download"))
            };
            actions = actions.child(secondary.ghost());
        }
        let primary = if active {
            self.action(i, Action::TurnOff, t!("settings.dictionary-none"))
        } else {
            self.use_button(i, installed)
        };
        actions.child(primary)
    }

    fn error_message(&self, i: usize, tokens: &Tokens) -> Option<AnyElement> {
        let (index, error) = self.error.as_ref()?;
        if *index != i {
            return None;
        }
        let message = match error {
            ErrorCode::Offline => t!("settings.dictionary-offline"),
            ErrorCode::NotFound => t!("settings.dictionary-missing"),
            ErrorCode::Timeout => t!("settings.dictionary-timeout"),
            ErrorCode::StorageFull => t!("settings.dictionary-disk"),
            ErrorCode::Corrupt => t!("settings.dictionary-invalid"),
            ErrorCode::Internal => t!("settings.dictionary-index"),
            _ => t!("settings.dictionary-failed"),
        };
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .text_size(type_size(13.))
                .text_color(tokens.danger)
                .child(div().min_w_0().child(text!(message)))
                .child(
                    button("dictionary-dismiss", t!("settings.dictionary-dismiss"))
                        .small()
                        .ghost()
                        .on_click(|_, _, cx| {
                            cx.global_mut::<Dictionaries>().error = None;
                            cx.refresh_windows();
                        }),
                )
                .into_any_element(),
        )
    }
}

fn lyrics_prompt(cx: &App) -> Option<AnyElement> {
    let state = cx.global::<Dictionaries>();
    let (installed, active) = (state.status)();
    if active.is_some() {
        return None;
    }
    // Offer a ready dictionary before suggesting even the smaller download.
    let i = state
        .pending
        .map(|(i, _)| i)
        .or_else(|| installed.iter().position(|ready| *ready))
        .or_else(|| state.error.as_ref().map(|(i, _)| *i))
        .unwrap_or(0);
    let tokens = Tokens::get(cx);
    let (name, size) = OPTIONS[i];
    let progress = state.progress(i);
    let detail = progress.clone().unwrap_or_else(|| {
        if installed[i] {
            t!("settings.dictionary-ready")
        } else if state.local(i) {
            t!("settings.dictionary-on-device")
        } else {
            t!("settings.dictionary-size", size = size)
        }
    });
    let description = div()
        .flex()
        .flex_col()
        .flex_basis(px(220.))
        .flex_grow(1.)
        .min_w_0()
        .gap_1()
        .child(text!(t!("settings.dictionary-needed")))
        .child(div().text_color(tokens.ink_muted).child(text!(t!(
            "settings.dictionary-choice",
            name = name,
            detail = detail.as_ref()
        ))));
    Some(
        div()
            .mx_3()
            .p_3()
            .rounded(px(12.))
            .bg(tokens.surface_raised)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(type_size(13.))
            .line_height(type_size(18.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(description)
                    .child(state.actions(i, installed[i], false, true)),
            )
            .children(progress.map(|label| {
                loading_line(
                    "lyrics-dictionary-progress",
                    label,
                    3.,
                    2.,
                    tokens,
                    !Category::Loading.enabled(cx),
                )
            }))
            .children(state.error_message(i, tokens))
            .into_any_element(),
    )
}

pub(super) struct Control;

impl Render for Control {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = cx.global::<Dictionaries>();
        let (installed, active) = (state.status)();
        let tokens = Tokens::get(cx);
        let mut column = div().flex().flex_col().w_full().min_w_0().gap_3();
        for (i, (name, size)) in OPTIONS.into_iter().enumerate() {
            let selected = active == Some(i);
            let progress = state.progress(i);
            let status = progress.clone().unwrap_or_else(|| {
                if selected {
                    t!("settings.dictionary-active")
                } else if installed[i] {
                    t!("settings.dictionary-ready")
                } else if state.local(i) {
                    t!("settings.dictionary-on-device")
                } else {
                    t!("settings.dictionary-available")
                }
            });
            let label = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(type_size(15.))
                        .child(name),
                )
                .child(
                    div()
                        .text_color(tokens.ink_muted)
                        .child(t!("settings.dictionary-size", size = size)),
                )
                .child(
                    div()
                        .rounded(px(8.))
                        .px_2()
                        .py(px(2.))
                        .text_size(type_size(12.))
                        .bg(if selected {
                            tokens.accent_soft_fill()
                        } else {
                            tokens.surface.into()
                        })
                        .text_color(if selected {
                            tokens.accent_soft_ink
                        } else {
                            tokens.ink_muted
                        })
                        .child(text!(status)),
                );
            let detail = if i == 0 {
                t!("settings.dictionary-compact")
            } else {
                t!("settings.dictionary-extended")
            };
            let description = div()
                .min_w_0()
                .flex_basis(px(260.))
                .flex_grow(1.)
                .flex()
                .flex_col()
                .gap_1()
                .child(label)
                .child(div().text_color(tokens.ink_muted).child(text!(detail)));
            column = column.child(
                div()
                    .p_4()
                    .min_w_0()
                    .rounded(px(12.))
                    .bg(tokens.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_size(type_size(13.))
                    .line_height(type_size(20.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(description)
                            .child(state.actions(i, installed[i], selected, false)),
                    )
                    .children(progress.map(|label| {
                        let still = !window.is_visible() || !Category::Loading.enabled(cx);
                        loading_line("settings-dictionary-progress", label, 3., 2., tokens, still)
                    }))
                    .children(state.error_message(i, tokens)),
            );
        }
        column
    }
}
