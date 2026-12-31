//! Folder management, server addresses and capabilities revealed by the disclosure button.

use au_contracts::engine::SourceStatus;
#[cfg(not(target_family = "wasm"))]
use au_contracts::engine::{Intent, SourceIntent};
#[cfg(not(target_family = "wasm"))]
use au_contracts::ids::SourceId;
use au_contracts::provider::SourceKind;
use au_ui_kit::controls::Sizable as _;
#[cfg(not(target_family = "wasm"))]
use au_ui_kit::controls::{ButtonVariants as _, IconSized as _, button, icon_button};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _, div, px,
    text,
};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{ClickEvent, PathPromptOptions, Window};

#[cfg(not(target_family = "wasm"))]
use super::super::model::{LocalRoot, is_opened_files, next_root_id, roots_options};
use super::super::model::{capability_labels, is_insecure_url, parse_roots};
use super::SourcesView;

impl SourcesView {
    #[cfg(not(target_family = "wasm"))]
    fn add_folder_to(&mut self, id: SourceId, _: &mut Window, cx: &mut Context<Self>) {
        self.picker_error = None;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(t!("sources.pick-folder-prompt")),
        });
        cx.spawn(async move |this, cx| {
            let outcome = picker.await;
            let _ = this.update(cx, |view, cx| {
                match outcome {
                    Ok(Ok(Some(paths))) => {
                        let slice = view.ui.engine.slices().sources.borrow().clone();
                        let Some(status) = slice.sources.iter().find(|s| s.config.id == id) else {
                            return;
                        };
                        if is_opened_files(&status.config) {
                            return;
                        }
                        let mut roots = parse_roots(&status.config.options);
                        let mut changed = false;
                        for path in paths {
                            let path_text = path.to_string_lossy().into_owned();
                            if !path_text.is_empty() && !roots.iter().any(|root| root.path == path_text) {
                                let root_id = next_root_id(&roots);
                                roots.push(LocalRoot {
                                    id: root_id,
                                    path: path_text,
                                });
                                changed = true;
                            }
                        }
                        if changed {
                            let mut config = status.config.clone();
                            config.options = roots_options(&roots);
                            view.ui
                                .engine
                                .dispatch(Intent::Source(SourceIntent::Update { config, secret: None }));
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        view.picker_error = Some(t!("sources.pick-folder-failed"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(not(target_family = "wasm"))]
    fn remove_folder_from(&mut self, id: SourceId, root_id: &str, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().sources.borrow().clone();
        let Some(status) = slice.sources.iter().find(|s| s.config.id == id) else {
            return;
        };
        if is_opened_files(&status.config) {
            return;
        }
        let mut roots = parse_roots(&status.config.options);
        if roots.len() <= 1 {
            return;
        }
        roots.retain(|root| root.id != root_id);
        if roots.is_empty() {
            return;
        }
        let mut config = status.config.clone();
        config.options = roots_options(&roots);
        self.ui
            .engine
            .dispatch(Intent::Source(SourceIntent::Update { config, secret: None }));
        cx.notify();
    }

    pub(super) fn render_source_details(
        &self,
        status: &SourceStatus,
        opened: bool,
        tokens: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = status.config.id;
        #[cfg(target_family = "wasm")]
        let _ = opened;
        if status.config.kind == SourceKind::Local {
            let roots = parse_roots(&status.config.options);
            #[cfg(not(target_family = "wasm"))]
            let can_remove_root = !opened && roots.len() > 1;
            let mut list = div().flex().flex_col().gap_1().w_full();
            for (idx, root) in roots.iter().enumerate() {
                let row = div()
                    .id(format!("source-{}-root-{idx}", id.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .bg(tokens.surface_raised)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Folder)
                                    .with_size(px(14.0))
                                    .text_color(tokens.ink_muted),
                            )
                            .child(
                                div()
                                    .id(format!("source-{}-root-path-{idx}", id.0))
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .text_color(tokens.ink)
                                    .child(text!(SharedString::from(root.path.clone()))),
                            ),
                    );
                #[cfg(not(target_family = "wasm"))]
                let row = if can_remove_root {
                    let root_id = root.id.clone();
                    let label = t!("sources.folder-remove", path = root.path.clone());
                    row.child(
                        icon_button(format!("source-{}-remove-root-{idx}", id.0), IconName::Close, label)
                            .sized(px(32.0), px(16.0))
                            .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                                view.remove_folder_from(id, &root_id, cx);
                            })),
                    )
                } else {
                    row
                };
                list = list.child(row);
            }
            #[cfg(not(target_family = "wasm"))]
            if !opened {
                list = list.child(
                    div().pt_1().flex().child(
                        button(format!("source-{}-add-folder", id.0), t!("sources.folder-add"))
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::AddFolder))
                            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                                view.add_folder_to(id, window, cx);
                            })),
                    ),
                );
            }
            return list.into_any_element();
        }

        let mut details = div().flex().flex_col().gap_2().w_full();
        if let Some(url) = &status.config.base_url {
            details = details.child(
                div()
                    .id(format!("source-url-{}", id.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(SharedString::from(url.clone()))),
            );
            if is_insecure_url(url) {
                details = details.child(
                    div()
                        .id(format!("source-insecure-{}", id.0))
                        .flex()
                        .items_start()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(tokens.surface_raised)
                        .border_1()
                        .border_color(tokens.warning)
                        .child(
                            Icon::new(IconName::DangerTriangle)
                                .with_size(px(14.0))
                                .text_color(tokens.warning),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.0))
                                .text_color(tokens.ink)
                                .child(text!(t!("sources.insecure"))),
                        ),
                );
            }
        }
        if let Some(username) = status.config.username.as_deref().filter(|u| !u.is_empty()) {
            details = details.child(
                div()
                    .id(format!("source-user-{}", id.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_subtle)
                    .child(text!(SharedString::from(username.to_owned()))),
            );
        }
        if status.config.enabled && matches!(status.config.kind, SourceKind::Jellyfin | SourceKind::Subsonic) {
            details = details.child(self.library_picker(&status.config, tokens, cx));
        }
        // Always read live capabilities from SourcesSlice so plugin capabilities appear once reported.
        if status.config.kind == SourceKind::HttpPlugin && !status.capabilities.is_empty() {
            let caps = capability_labels(status.capabilities);
            let mut chips = div().flex().flex_wrap().gap_1();
            for (idx, cap) in caps.into_iter().enumerate() {
                chips = chips.child(
                    div()
                        .id(format!("source-{}-cap-{idx}", id.0))
                        .px_2()
                        .py(px(2.0))
                        .rounded(px(999.0))
                        .bg(tokens.accent_soft_fill())
                        .text_size(px(11.0))
                        .text_color(tokens.accent_soft_ink)
                        .child(text!(cap)),
                );
            }
            details = details.child(chips);
        }
        details.into_any_element()
    }
}
