//! Desktop owns networking, verification and installation. Other clients omit this panel.
use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use au_ui_kit::{
    UiCx,
    controls::{ButtonVariants as _, Disableable as _, button, switch_only},
    follow, follow_when, t,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{AnyElement, App, Context, Global, IntoElement, ParentElement as _, Styled as _, div, px, text};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::{mpsc, watch};

pub const AUTO: &str = "updates.auto";
pub const PRIVATE: &str = "updates.github_cli";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    Current,
    Unavailable,
    Invalid,
    Downloading(String),
    Ready(String),
    Managed,
}

pub struct Updates {
    pub status: watch::Receiver<Arc<Status>>,
    pub check: mpsc::Sender<()>,
    pub restart: Arc<AtomicBool>,
}
impl Global for Updates {}

pub fn observe<V: 'static>(cx: &mut Context<V>) {
    if let Some(state) = cx.try_global::<Updates>() {
        let status = state.status.clone();
        follow(&status, cx, |_: &mut V, _, cx| cx.notify());
    }
}

pub(super) fn watch_settings<V: 'static>(ui: &UiCx, cx: &mut Context<V>) {
    observe(cx);
    follow_when(
        &ui.engine.slices().settings,
        cx,
        |a, b| {
            a.privacy_offline_only() != b.privacy_offline_only()
                || [AUTO, PRIVATE].iter().any(|key| a.ui::<bool>(key) != b.ui::<bool>(key))
        },
        |_, _, _| {},
    );
}

fn restart(cx: &mut App) {
    if let Some(state) = cx.try_global::<Updates>()
        && matches!(&**state.status.borrow(), Status::Ready(_))
    {
        state.restart.store(true, Ordering::Release);
        cx.quit();
    }
}

pub fn banner(cx: &App) -> Option<AnyElement> {
    let state = cx.try_global::<Updates>()?;
    let status = state.status.borrow();
    let Status::Ready(version) = &**status else { return None };
    let tokens = *au_ui_kit::Tokens::get(cx);
    Some(
        h_flex()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .w_full()
            .flex_shrink_0()
            .px_4()
            .py_2()
            .bg(tokens.surface_raised)
            .text_color(tokens.ink)
            .child(text!(t!("settings.update.ready", version = version.clone())))
            .child(
                button("update-restart", t!("settings.update.restart"))
                    .primary()
                    .on_click(|_, _, cx| restart(cx)),
            )
            .into_any_element(),
    )
}

pub(super) fn panel(ui: &UiCx, cx: &App) -> Option<AnyElement> {
    let state = cx.try_global::<Updates>()?;
    let settings = ui.engine.slices().settings.borrow();
    let offline = settings.privacy_offline_only();
    let status = state.status.borrow();
    let muted = au_ui_kit::Tokens::get(cx).ink_muted;
    let reason = if offline {
        t!("settings.update.offline")
    } else {
        match &**status {
            Status::Idle => t!("settings.update.idle"),
            Status::Current => t!("settings.update.current"),
            Status::Unavailable => t!("settings.update.unavailable"),
            Status::Invalid => t!("settings.update.invalid"),
            Status::Managed => t!("settings.update.managed"),
            Status::Checking => t!("settings.update.checking"),
            Status::Downloading(v) => t!("settings.update.downloading", version = v.clone()),
            Status::Ready(v) => t!("settings.update.ready", version = v.clone()),
        }
    };
    let mut panel = v_flex()
        .gap_3()
        .w_full()
        .p_4()
        .rounded(px(12.))
        .bg(au_ui_kit::Tokens::get(cx).surface)
        .child(text!(t!("settings.update.title")));
    if !matches!(&**status, Status::Managed) {
        for (index, (name, label, help, default)) in [
            (AUTO, t!("settings.update.auto"), t!("settings.update.auto-help"), true),
            (
                PRIVATE,
                t!("settings.update.private"),
                t!("settings.update.private-help"),
                false,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let engine = ui.engine.clone();
            let on = settings.ui::<bool>(name).unwrap_or(default);
            panel = panel.child(
                h_flex()
                    .gap_3()
                    .w_full()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(text!(id = ("update-label", index), label.clone()))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child(text!(id = ("update-description", index), help)),
                            ),
                    )
                    .child(switch_only(name, label, on).on_change(move |next, _, _| {
                        engine.dispatch(Intent::Settings(SettingsIntent::Set {
                            key: SettingKey::Ui(name.into()),
                            value: (*next).into(),
                        }));
                    })),
            );
        }
        let check = state.check.clone();
        panel = panel.child(
            h_flex().child(
                button("update-check", t!("settings.update.check"))
                    .disabled(
                        offline || matches!(&**status, Status::Checking | Status::Downloading(_) | Status::Ready(_)),
                    )
                    .on_click(move |_, _, _| {
                        let _ = check.try_send(());
                    }),
            ),
        );
    }
    Some(
        panel
            .child(div().text_color(muted).text_size(px(13.)).child(text!(reason)))
            .into_any_element(),
    )
}
