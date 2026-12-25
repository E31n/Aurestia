//! The privacy rows that come from installed widgets with network access.

use au_contracts::engine::SettingsSlice;
use au_contracts::widget::{Permission, WidgetsSlice};
use au_ui_kit::{Tokens, t};
use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    TestSupportExt as _, div, px, text,
};

pub(super) struct PrivacyWidget {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) help: SharedString,
}

pub(super) fn privacy_widgets(widgets: &WidgetsSlice) -> Vec<PrivacyWidget> {
    widgets
        .installed
        .iter()
        .filter_map(|widget| {
            let hosts: Vec<String> = widget
                .grants
                .iter()
                .filter_map(|grant| match grant {
                    Permission::Net { host } => Some(host.clone()),
                    _ => None,
                })
                .collect();
            if hosts.is_empty() {
                return None;
            }
            let help = if hosts.len() == 1 {
                t!("settings.privacy.widget-help-one", host = hosts[0].clone())
            } else {
                t!("settings.privacy.widget-help-many", host = hosts.join(", "))
            };
            Some(PrivacyWidget {
                id: widget.id.0.clone(),
                name: widget.name.clone(),
                help,
            })
        })
        .collect()
}

pub(super) fn widget_matches(widget: &PrivacyWidget, query: &str) -> bool {
    widget.name.to_lowercase().contains(query) || widget.help.to_string().to_lowercase().contains(query)
}

pub(super) fn widget_row(widget: &PrivacyWidget, settings: &SettingsSlice, tokens: Tokens) -> AnyElement {
    let blocked = settings.privacy_offline_only();
    let state = if blocked {
        t!("settings.privacy.status-blocked")
    } else {
        t!("settings.privacy.status-allowed")
    };
    div()
        .id(format!("service-widget-{}", widget.id))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .py_3()
        .border_b_1()
        .border_color(tokens.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(tokens.ink)
                        .child(text!(widget.name.clone())),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(widget.help.clone())),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .max_w(px(520.0))
                .flex_shrink_0()
                .opacity(if blocked { 0.5 } else { 1.0 })
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(state)),
                ),
        )
        .test_support()
        .a11y_disabled(blocked)
        .into_any_element()
}
