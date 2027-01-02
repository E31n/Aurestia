//! Layout shared by normal, modified and search results.
use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_ui_kit::controls::{IconSized as _, Sizable as _, empty_state, icon, icon_button};
use au_ui_kit::{IconName, Tokens, t, type_size};
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    TestSupportExt as _, div, px, text,
};

use super::super::format::format_value;
use super::super::privacy::widget_row;
use super::{RowControl, RowData, Section, SettingsView, group_title, is_changed};

impl SettingsView {
    fn reset_button(&self, key: &SettingKey, label: &gpui_kit::SharedString) -> Button {
        let title = t!("settings.reset", name = label.to_string());
        let engine = self.ui.engine.clone();
        let key = key.clone();
        icon_button(format!("reset-{key}"), IconName::UndoLeftRound, title)
            .sized(px(30.), px(16.))
            .on_click(move |_, _, _| {
                // Removing just the new key would revive the old visualizer choice.
                let intent = if super::super::is_color_style(&key) {
                    SettingsIntent::Set {
                        key: key.clone(),
                        value: super::super::ColorStyle::default().name().into(),
                    }
                } else {
                    SettingsIntent::Reset { key: key.clone() }
                };
                engine.dispatch(Intent::Settings(intent));
            })
    }

    fn row_element(&self, row: &RowData, settings: &SettingsSlice, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let tokens = *Tokens::get(cx);
        let (stacked, control) = match &row.control {
            RowControl::Key(key) => {
                let editor = self.controls.get(key);
                let stacked = matches!(
                    key,
                    SettingKey::ShuffleRules | SettingKey::LyricsTranslateService | SettingKey::DownloadsFolder
                ) || (narrow && !editor.is_some_and(|editor| editor.read(cx).is_switch()));
                (stacked, editor.map(|view| view.clone().into_any_element()))
            }
            RowControl::Custom(_) => {
                let stacked = narrow
                    || matches!(
                        row.label,
                        "sound.equalizer"
                            | "settings.dictionary-label"
                            | "settings.storage.backup-label"
                            | "settings.storage.database-label"
                            | "settings.storage.location-label"
                            | "settings.about.version-label"
                            | "settings.about.licences-label"
                            | "settings.shortcuts.row-label"
                            | "mini.title"
                            | "mini.shortcuts"
                            | "settings.scrobble.listenbrainz-label"
                            | "settings.scrobble.lastfm-label"
                    );
                let view = self.custom.get(row.label).cloned();
                if row.help.is_empty() {
                    return div().min_w_0().w_full().py_4().children(view).into_any_element();
                }
                (stacked, view.map(IntoElement::into_any_element))
            }
        };
        let label = t!(row.label);
        let mut heading = div().flex().flex_wrap().items_center().gap_2().min_h(px(22.)).child(
            div()
                .min_w_0()
                .text_size(type_size(15.))
                .line_height(type_size(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink)
                .child(text!(label.clone())),
        );
        if let RowControl::Key(key) = &row.control
            && is_changed(key, settings)
        {
            let default = format_value(key, &key.default_value());
            let default_text = t!("settings.default-value", value = default.to_string());
            heading = heading.child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .text_size(type_size(13.))
                    .text_color(tokens.ink_muted)
                    .child(self.reset_button(key, &label))
                    .child(div().min_w_0().child(text!(default_text))),
            );
        } else if let Some(key) = row.font_key()
            && settings.values.contains_key(&key)
        {
            heading = heading.child(self.reset_button(&key, &label));
        }
        let description = div().min_w_0().flex().flex_col().gap_1().child(heading).child(
            div()
                .text_size(type_size(13.))
                .line_height(type_size(20.))
                .text_color(tokens.ink_muted)
                .child(text!(t!(row.help))),
        );
        let row = div()
            .id(format!("settings-row-{}", row.label))
            .test_support()
            .flex()
            .w_full()
            .flex_shrink_0()
            .py(px(if narrow { 14. } else { 16. }));
        if stacked {
            row.flex_col()
                .gap_3()
                .child(description)
                .children(control)
                .into_any_element()
        } else {
            row.items_center()
                .justify_between()
                .gap_5()
                .child(description.flex_1())
                .child(
                    div()
                        .min_w_0()
                        .max_w(px(360.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .children(control),
                )
                .into_any_element()
        }
    }

    pub(super) fn sections(
        &self,
        sections: &[Section<'_>],
        settings: &SettingsSlice,
        narrow: bool,
        stacked: bool,
        filtering: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let tokens = *Tokens::get(cx);
        let mut content = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(940.))
            .mx_auto()
            .gap_5()
            .pb_10();
        if sections.is_empty() {
            let modified_empty = self.modified && self.query.trim().is_empty();
            content = content.child(div().h(px(260.)).child(empty_state(
                IconName::Search,
                if modified_empty {
                    t!("settings.modified-empty")
                } else {
                    t!("settings.search-empty-title")
                },
                if modified_empty {
                    t!("settings.modified-empty-help")
                } else {
                    t!("settings.search-empty-help")
                },
            )));
        } else {
            for section in sections {
                let mut block = div()
                    .id(format!("settings-section-{}", section.page.id))
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .justify_center()
                                    .size(px(if filtering { 32. } else { 40. }))
                                    .rounded(px(12.))
                                    .bg(tokens.accent_soft_fill())
                                    .text_color(tokens.accent_soft_ink)
                                    .child(icon(section.page.icon).with_size(px(if filtering { 18. } else { 22. }))),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(type_size(if filtering {
                                        20.
                                    } else if narrow {
                                        23.
                                    } else {
                                        26.
                                    }))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(text!(t!(section.page.title))),
                            ),
                    );
                let mut rows = section.rows.iter().peekable();
                while let Some(row) = rows.next() {
                    let group = if filtering {
                        None
                    } else {
                        group_title(section.page, row)
                    };
                    let mut surface = panel(tokens, narrow).child(self.row_element(row, settings, stacked, cx));
                    while let Some(next) = rows.next_if(|r| filtering || group_title(section.page, r) == group) {
                        surface = surface
                            .child(div().h(px(1.)).w_full().bg(tokens.border))
                            .child(self.row_element(next, settings, stacked, cx));
                    }
                    let mut section_box = div().flex().flex_col().gap(px(10.));
                    if let Some(key) = group {
                        section_box = section_box.child(
                            div()
                                .px_1()
                                .text_size(type_size(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.ink_muted)
                                .child(text!(id = key, t!(key))),
                        );
                    }
                    block = block.child(section_box.child(surface));
                }
                if !section.widgets.is_empty() {
                    block = block.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .px_1()
                                    .text_size(type_size(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink_muted)
                                    .child(text!(t!("settings.group-widgets"))),
                            )
                            .child(
                                panel(tokens, narrow)
                                    .children(section.widgets.iter().map(|w| widget_row(w, settings, tokens))),
                            ),
                    );
                }
                content = content.child(block);
            }
        }

        content
    }
}

fn panel(tokens: Tokens, narrow: bool) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .w_full()
        .bg(tokens.surface)
        .rounded(px(14.))
        .border_1()
        .border_color(tokens.border)
        .px(px(if narrow { 14. } else { 20. }))
}
