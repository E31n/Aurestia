//! Desktop owns networking, verification and installation. Other clients omit this panel.
use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use au_ui_kit::{
    IconName, UiCx,
    controls::{ButtonVariants as _, Disableable as _, Sizable as _, button, icon_button, switch_only},
    follow, follow_when, t, type_size,
};
use gpui_kit::component::{button::Button, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Global, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, text,
};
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
    NoStableRelease,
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

pub(crate) fn watch_settings<V: 'static>(ui: &UiCx, cx: &mut Context<V>) {
    let Some(state) = cx.try_global::<Updates>() else {
        return;
    };
    let status = state.status.clone();
    follow(&status, cx, |_, _, _| {});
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

fn description(status: &Status) -> SharedString {
    match status {
        Status::Idle => t!("settings.update.idle"),
        Status::Current => t!("settings.update.current"),
        Status::NoStableRelease => t!("settings.update.no-stable"),
        Status::Unavailable => t!("settings.update.unavailable"),
        Status::Invalid => t!("settings.update.invalid"),
        Status::Managed => t!("settings.update.managed"),
        Status::Checking => t!("settings.update.checking"),
        Status::Downloading(v) => t!("settings.update.downloading", version = v.clone()),
        Status::Ready(v) => t!("settings.update.ready", version = v.clone()),
    }
}

/// The desktop worker owns the staged file and only reports phases, never a byte count.
pub(crate) fn title_action(ui: &UiCx, compact: bool, cx: &App) -> Option<Button> {
    let state = cx.try_global::<Updates>()?;
    let status = state.status.borrow();
    let detail = description(&status);
    let action = match &**status {
        Status::Managed => return None,
        Status::Ready(_) => {
            let label = t!("settings.update.restart");
            let restart_button = if compact {
                icon_button("update-restart", IconName::Refresh, label)
            } else {
                button("update-restart", label).small().h(px(32.))
            };
            restart_button
                .primary()
                .tooltip(detail)
                .on_click(|_, _, cx| restart(cx))
        }
        _ if ui.engine.slices().settings.borrow().privacy_offline_only() => return None,
        Status::Checking | Status::Downloading(_) => {
            let progress = if compact {
                Button::new("update-progress").size(px(32.))
            } else {
                let label = if matches!(&**status, Status::Checking) {
                    t!("settings.update.busy-check")
                } else {
                    t!("settings.update.busy-download")
                };
                button("update-progress", label).small().h(px(32.))
            };
            progress
                .ghost()
                .loading(true)
                .accessibility_label(detail.clone())
                .tooltip(detail)
        }
        Status::Idle | Status::Current | Status::NoStableRelease | Status::Invalid | Status::Unavailable => {
            let icon = match &**status {
                Status::Current | Status::NoStableRelease => IconName::CheckCircle,
                Status::Invalid | Status::Unavailable => IconName::DangerCircle,
                _ => IconName::CloudDownload,
            };
            let tooltip = if matches!(&**status, Status::Idle) {
                t!("settings.update.check")
            } else {
                t!("settings.update.check-again", status = detail.to_string())
            };
            let check = state.check.clone();
            icon_button("shell-update-check", icon, t!("settings.update.check"))
                .tooltip(tooltip)
                .on_click(move |_, _, _| {
                    let _ = check.try_send(());
                })
        }
    };
    Some(action)
}

pub(super) fn panel(ui: &UiCx, cx: &App) -> Option<AnyElement> {
    let state = cx.try_global::<Updates>()?;
    let settings = ui.engine.slices().settings.borrow();
    let offline = settings.privacy_offline_only();
    let status = state.status.borrow();
    let muted = au_ui_kit::Tokens::get(cx).ink_muted;
    let ready = matches!(&**status, Status::Ready(_));
    let reason = if offline && !ready {
        t!("settings.update.offline")
    } else {
        description(&status)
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
                                    .text_size(type_size(12.))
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
        let action = if ready {
            button("about-update-restart", t!("settings.update.restart"))
                .primary()
                .on_click(|_, _, cx| restart(cx))
        } else {
            let check = state.check.clone();
            button("update-check", t!("settings.update.check"))
                .disabled(offline || matches!(&**status, Status::Checking | Status::Downloading(_)))
                .on_click(move |_, _, _| {
                    let _ = check.try_send(());
                })
        };
        let mut actions = h_flex().flex_wrap().gap_2().child(action);
        if !offline && matches!(&**status, Status::NoStableRelease) {
            actions = actions.child(
                button("update-releases", t!("settings.update.releases"))
                    .icon(IconName::SquareTopUp)
                    .on_click(|_, _, cx| cx.open_url("https://github.com/E31n/Aurestia/releases")),
            );
        }
        panel = panel.child(actions);
    }
    Some(
        panel
            .child(div().text_color(muted).text_size(type_size(13.)).child(text!(reason)))
            .into_any_element(),
    )
}
