//! A catalog entry can request an install, never toggle a local plugin with the same ID.

use au_contracts::engine::{CatalogPlugin, PluginCatalog, PluginChange, SourcesSlice};
use au_ui_kit::controls::{Disableable as _, switch_only};
use au_ui_kit::{Tokens, t, type_size};
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _, SharedString, Styled as _,
    TestSupportExt as _, div, text,
};

use super::{Page, PluginsView};

impl PluginsView {
    pub(super) fn entry(
        &self,
        index: usize,
        plugin: &CatalogPlugin,
        catalog: &PluginCatalog,
        sources: &SourcesSlice,
        cx: &mut Context<Self>,
    ) -> Div {
        let tokens = *Tokens::get(cx);
        let permission = if plugin.hosts.is_empty() {
            t!("settings.plugins.reaches-nothing")
        } else {
            t!("settings.plugins.reaches", hosts = plugin.hosts.join(", "))
        };
        let details = if plugin.author.is_empty() {
            t!(
                "settings.plugins.version-id",
                version = plugin.version.clone(),
                id = plugin.id.clone()
            )
        } else {
            t!(
                "settings.plugins.details",
                version = plugin.version.clone(),
                author = plugin.author.clone(),
                id = plugin.id.clone()
            )
        };
        let mut words = v_flex()
            .min_w_0()
            .flex_1()
            .gap_1()
            .child(
                div()
                    .text_size(type_size(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(
                        id = ("catalog-title", index),
                        SharedString::from(plugin.title.clone())
                    )),
            )
            .child(
                div()
                    .text_color(tokens.ink_subtle)
                    .child(text!(id = ("catalog-info", index), details)),
            );
        if !plugin.description.is_empty() {
            words = words.child(div().text_color(tokens.ink_muted).child(text!(
                id = ("catalog-description", index),
                SharedString::from(plugin.description.clone())
            )));
        }
        words = words.child(
            div()
                .text_color(tokens.ink_subtle)
                .child(text!(id = ("catalog-permission", index), permission.clone())),
        );
        let row = h_flex().gap_3().border_t_1().border_color(tokens.border).py_3();
        if let Some(installed) = sources.plugins.iter().find(|p| p.id.eq_ignore_ascii_case(&plugin.id)) {
            return row.child(words.child(div().text_color(tokens.ink_muted).child(text!(
                id = ("catalog-installed", index),
                t!("settings.plugins.manage", name = installed.name.clone())
            ))));
        }

        let label = t!("settings.plugins.enable", name = plugin.title.clone());
        let title = t!("settings.plugins.trust", repository = catalog.repository.clone());
        let details = t!(
            "settings.plugins.confirm",
            name = plugin.title.clone(),
            version = plugin.version.clone(),
            id = plugin.id.clone()
        );
        let description = format!("{details}\n\n{permission}");
        let blocked = self.offline() || sources.plugin_install.as_ref().is_some_and(|i| i.busy);
        let generation = self.browser.generation;
        let weak = cx.weak_entity();
        let toggle = switch_only(("catalog-switch", index), label, false)
            .disabled(blocked)
            .on_change(move |on, window, cx| {
                if !*on {
                    return;
                }
                let weak = weak.clone();
                let title = title.clone();
                let description = description.clone();
                window.open_alert_dialog(cx, move |alert, _, _| {
                    let weak = weak.clone();
                    alert
                        .title(title.clone())
                        .description(description.clone())
                        .confirm()
                        .ok_text(t!("settings.plugins.install"))
                        .cancel_text(t!("settings.plugins.cancel"))
                        .on_ok(move |_, _, cx| {
                            let _ = weak.update(cx, |view, _| view.install(generation, index));
                            true
                        })
                });
            });
        row.child(words)
            .child(div().id(("catalog-switch-slot", index)).test_support().child(toggle))
    }

    fn install(&self, generation: u64, index: usize) {
        // The dialog may outlive a refresh or a change in the installed set.
        if generation != self.browser.generation || self.offline() {
            return;
        }
        let Page::Ready(catalog) = &self.browser.page else {
            return;
        };
        let Some(plugin) = catalog.plugins.get(index) else {
            return;
        };
        let sources = self.ui.engine.slices().sources.borrow().clone();
        if sources.plugin_folder.is_none()
            || sources.plugin_install.as_ref().is_some_and(|i| i.busy)
            || sources.plugins.iter().any(|p| p.id.eq_ignore_ascii_case(&plugin.id))
        {
            return;
        }
        self.change(PluginChange::Install {
            repository: catalog.repository.clone(),
            id: plugin.id.clone(),
            digest: catalog.digest.clone(),
        });
    }
}
