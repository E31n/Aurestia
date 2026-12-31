//! Keep the selection local until Apply. A changed source invalidates both the list and the draft.

use au_contracts::engine::{Intent, Query, QueryResult, SourceIntent};
use au_contracts::ids::SourceId;
use au_contracts::provider::SourceConfig;
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, Sizable as _, button, switch_only};
use au_ui_kit::{Tokens, t};
use gpui_kit::{
    AnyElement, ClickEvent, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Task, div, px, text,
};

use super::SourcesView;

pub(super) struct Picker {
    config: SourceConfig,
    rows: Option<Vec<(String, String)>>,
    selected: Vec<String>,
    loading: Option<Task<()>>,
}

impl Picker {
    pub(super) fn matches(&self, config: &SourceConfig) -> bool {
        &self.config == config
    }

    pub(super) fn source(&self) -> SourceId {
        self.config.id
    }

    fn selection(&self) -> Option<SourceConfig> {
        let rows = self.rows.as_ref()?;
        let ids: Vec<_> = rows
            .iter()
            .filter(|(id, _)| self.selected.contains(id))
            .map(|(id, _)| id)
            .collect();
        if ids.is_empty() {
            return None;
        }
        let mut config = self.config.clone();
        if ids.len() == rows.len() {
            if let Some(options) = config.options.as_object_mut() {
                options.remove("libraryIds");
            }
        } else {
            config.options["libraryIds"] = serde_json::json!(ids);
        }
        config.library_ids().ok()?;
        Some(config)
    }
}

#[cfg(test)]
#[test]
fn a_draft_preserves_server_options_and_requires_at_least_one_library() {
    use au_contracts::provider::SourceKind;
    use serde_json::json;

    let mut picker = Picker {
        config: SourceConfig {
            id: SourceId(8),
            kind: SourceKind::Subsonic,
            name: "Server".into(),
            base_url: None,
            username: None,
            priority: 1,
            enabled: true,
            options: json!({"apiKey":true, "libraryIds":["gone"]}),
        },
        rows: Some(vec![("a".into(), "First".into()), ("b".into(), "Second".into())]),
        selected: vec!["gone".into()],
        loading: None,
    };
    assert!(picker.selection().is_none());
    picker.selected.push("b".into());
    let config = picker.selection().unwrap();
    assert_eq!(config.options, json!({"apiKey":true, "libraryIds":["b"]}));
    assert_eq!(
        super::super::model::build_server_options(config.kind, &config.options, None),
        config.options
    );
    picker.selected.push("a".into());
    assert_eq!(picker.selection().unwrap().options, json!({"apiKey":true}));
}

impl SourcesView {
    fn load_libraries(&mut self, config: SourceConfig, cx: &mut Context<Self>) {
        let engine = self.ui.engine.clone();
        let source = config.id;
        let loading = cx.spawn(async move |this, cx| {
            let result = engine.query(Query::SourceLibraries { source }).await;
            let _ = this.update(cx, |view, cx| {
                let Some(picker) = view.libraries.as_mut().filter(|picker| picker.source() == source) else {
                    return;
                };
                if let Ok(QueryResult::SourceLibraries(rows)) = result {
                    picker.selected = picker
                        .config
                        .library_ids()
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| rows.iter().map(|(key, _)| key.clone()).collect());
                    picker.rows = Some(rows);
                }
                picker.loading = None;
                cx.notify();
            });
        });
        self.libraries = Some(Picker {
            config,
            rows: None,
            selected: Vec::new(),
            loading: Some(loading),
        });
        cx.notify();
    }

    fn save_libraries(&mut self, config: SourceConfig, cx: &mut Context<Self>) {
        let Some(picker) = self.libraries.take() else { return };
        if config != picker.config
            && self
                .ui
                .engine
                .slices()
                .sources
                .borrow()
                .sources
                .iter()
                .any(|s| s.config == picker.config)
        {
            self.ui
                .engine
                .dispatch(Intent::Source(SourceIntent::Update { config, secret: None }));
        }
        cx.notify();
    }

    pub(super) fn library_picker(&self, config: &SourceConfig, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = config.id.0;
        let saved = config.library_ids().ok().flatten();
        let label = match &saved {
            Some(ids) => t!("sources.libraries-selected", count = ids.len() as u32),
            None => t!("sources.libraries-all"),
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(12.0))
            .text_color(tokens.ink_muted)
            .child(text!(label));
        let Some(picker) = self.libraries.as_ref().filter(|picker| picker.matches(config)) else {
            let config = config.clone();
            return panel
                .child(
                    div().flex().child(
                        button(format!("libraries-open-{id}"), t!("sources.libraries-choose"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                                view.load_libraries(config.clone(), cx);
                            })),
                    ),
                )
                .into_any_element();
        };
        match &picker.rows {
            None if picker.loading.is_some() => panel = panel.child(text!(t!("sources.libraries-loading"))),
            None => panel = panel.child(text!(t!("sources.libraries-failed"))),
            Some(rows) if rows.is_empty() => panel = panel.child(text!(t!("sources.libraries-empty"))),
            Some(rows) => {
                let stale = picker.selected.iter().any(|key| !rows.iter().any(|(id, _)| key == id));
                panel = panel.child(text!(if stale {
                    t!("sources.libraries-stale")
                } else {
                    t!("sources.libraries-hint")
                }));
                for (index, (key, name)) in rows.iter().enumerate() {
                    let selected = picker.selected.contains(key);
                    let key = key.clone();
                    let name = SharedString::from(name.clone());
                    let toggle = switch_only(format!("library-{id}-{index}"), name.clone(), selected).on_change(
                        cx.listener(move |view, next: &bool, _, cx| {
                            if let Some(picker) = &mut view.libraries {
                                picker.selected.retain(|item| item != &key);
                                if *next {
                                    picker.selected.push(key.clone());
                                }
                                cx.notify();
                            }
                        }),
                    );
                    panel = panel.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(toggle)
                            .child(div().flex_1().min_w_0().text_color(tokens.ink).child(text!(name))),
                    );
                }
            }
        }
        let mut actions = div().flex().flex_wrap().gap_2();
        if picker.rows.as_ref().is_some_and(|rows| !rows.is_empty()) {
            let selection = picker.selection();
            actions = actions.child(
                button(format!("libraries-save-{id}"), t!("sources.libraries-apply"))
                    .small()
                    .disabled(selection.is_none())
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                        if let Some(config) = &selection {
                            view.save_libraries(config.clone(), cx);
                        }
                    })),
            );
        }
        if saved.is_some() {
            let mut reset = config.clone();
            if let Some(options) = reset.options.as_object_mut() {
                options.remove("libraryIds");
            }
            actions = actions.child(
                button(format!("libraries-all-{id}"), t!("sources.libraries-reset"))
                    .small()
                    .ghost()
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                        view.save_libraries(reset.clone(), cx);
                    })),
            );
        }
        actions = actions.child(
            button(format!("libraries-cancel-{id}"), t!("sources.form-cancel"))
                .small()
                .ghost()
                .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                    view.libraries = None;
                    cx.notify();
                })),
        );
        panel.child(actions).into_any_element()
    }
}
