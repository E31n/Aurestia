//! The interface font is a device preference. A missing family can return on the next launch.

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::nav::Route;
use au_ui_kit::controls::{DropdownState, Entry, dropdown, dropdown_state, icon_button, on_choose};
use au_ui_kit::{IconName, Tokens, UiCx, follow_when, font_family, set_ui_font, t};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, TestSupportExt as _, Window, div, px, text,
};
use serde_json::json;

const SETTING: &str = "font.family";

fn key() -> SettingKey {
    SettingKey::Ui(SETTING.into())
}

fn preference(family: &str) -> SettingsIntent {
    if family.is_empty() {
        SettingsIntent::Reset { key: key() }
    } else {
        SettingsIntent::Set {
            key: key(),
            value: json!(family),
        }
    }
}

// GPUI already sorts and deduplicates names. DirectWrite also lists vertical variants.
fn selectable(mut names: Vec<String>) -> Vec<String> {
    names.retain(|name| !name.trim().is_empty() && !name.starts_with('@') && name != font_family());
    names
}

fn installed(family: &str, families: &[String]) -> bool {
    families.binary_search_by(|name| name.as_str().cmp(family)).is_ok()
}

fn apply(settings: &SettingsSlice, cx: &mut App) {
    let saved = settings.ui::<String>(SETTING);
    let family = saved
        .as_deref()
        .filter(|name| installed(name, &selectable(cx.text_system().all_font_names())));
    set_ui_font(family, cx);
}

fn changed(before: &SettingsSlice, after: &SettingsSlice) -> bool {
    let key = key();
    before.values.get(&key) != after.values.get(&key)
}

/// Called once by the shell, independently of whether Settings has ever been opened.
pub(crate) fn watch<V: 'static>(ui: &UiCx, cx: &mut Context<V>) {
    let settings = &ui.engine.slices().settings;
    follow_when(settings, cx, changed, |_, settings, cx| apply(&settings, cx));
    apply(&settings.borrow(), cx);
}

struct Picker {
    ui: UiCx,
    families: Vec<String>,
    list: Entity<DropdownState>,
    _choice: Subscription,
}

pub(super) fn picker(_: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let families = selectable(cx.text_system().all_font_names());
    picker_with_families(ui, families, window, cx)
}

fn picker_with_families(ui: UiCx, families: Vec<String>, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        let mut entries = vec![Entry::new("", t!("settings.appearance.font-default"))];
        entries.extend(families.iter().map(|name| Entry::new(name.clone(), name.clone())));
        let list = dropdown_state(entries, "", window, cx);
        let choice = on_choose(&list, cx, |picker: &mut Picker, family, _| {
            picker.ui.engine.dispatch(Intent::Settings(preference(family)));
        });
        follow_when(&ui.engine.slices().settings, cx, changed, |_, _, _| {});
        Picker {
            ui,
            families,
            list,
            _choice: choice,
        }
    })
    .into()
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.ui.engine.slices().settings.borrow();
        let saved = settings.ui::<String>(SETTING);
        let family = saved.as_deref().filter(|name| installed(name, &self.families));
        let selected = family.unwrap_or_default();
        if self
            .list
            .read(cx)
            .selected_value()
            .is_none_or(|value| value != selected)
        {
            self.list.update(cx, |list, cx| {
                list.set_selected_value(&selected.to_owned().into(), window, cx)
            });
        }

        let label = t!("settings.appearance.font-label");
        // The menu and reset action must remain legible even for a symbol face.
        let mut controls = div()
            .font_family(font_family())
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(dropdown(
                "choices-ui.font.family",
                &self.list,
                label.clone(),
                px(248.),
                self.families.is_empty(),
                cx,
            ));
        let modified = settings.values.contains_key(&key());
        if modified {
            let engine = self.ui.engine.clone();
            let reset = t!("settings.reset", name = label.to_string());
            controls = controls.child(
                icon_button("reset-ui.font.family", IconName::UndoLeftRound, reset)
                    .on_click(move |_, _, _| engine.dispatch(Intent::Settings(preference("")))),
            );
        }
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_1()
            .w(px(288.))
            .max_w_full()
            .min_w_0()
            .child(controls)
            .child(
                div()
                    .id("ui-font-preview")
                    .font_family(family.unwrap_or(font_family()).to_owned())
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .child(text!(t!("settings.appearance.font-preview")))
                    .test_support(),
            );
        if modified && family.is_none() {
            panel = panel.child(
                div()
                    .id("ui-font-missing")
                    .text_color(Tokens::get(cx).warning)
                    .text_size(px(13.))
                    .child(text!(t!("settings.appearance.font-missing")))
                    .test_support(),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_skips_vertical_faces_and_the_bundled_default() {
        let families = selectable(vec![
            "  ".into(),
            "@Vertical".into(),
            font_family().into(),
            "Sample Sans".into(),
            "Sample Serif".into(),
        ]);
        assert_eq!(families, ["Sample Sans", "Sample Serif"]);
        assert!(installed("Sample Serif", &families));
        assert!(!installed("Absent", &families));
    }

    #[cfg(not(target_family = "wasm"))]
    #[gpui_kit::test]
    fn choosing_an_installed_face_stores_its_family_name(cx: &mut gpui_kit::TestAppContext) {
        use au_testkit::FakeEngine;
        use au_ui_kit::{Nav, home};
        use gpui_kit::component::Root;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(au_ui_kit::init);
        let engine = FakeEngine::new();
        let ui = cx.update(|cx| UiCx {
            engine: engine.clone(),
            nav: Nav::new(home(), cx),
        });
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let picker = picker_with_families(ui, vec!["Sample Sans".into(), "Sample Serif".into()], window, cx);
            Root::new(picker, window, cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("choices-ui.font.family", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        assert_eq!(
            engine.intents().last(),
            Some(&Intent::Settings(SettingsIntent::Set {
                key: SettingKey::Ui("font.family".into()),
                value: json!("Sample Sans"),
            }))
        );
    }
}
