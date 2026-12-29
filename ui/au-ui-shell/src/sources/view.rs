//! The Sources manager page: lists every source with status, folders/addresses, switch, menu, and add/edit forms.

use au_contracts::engine::{Intent, SourceIntent, SourceState, SourceStatus};
use au_contracts::ids::SourceId;
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_ui_kit::controls::{
    ButtonVariants as _, DropdownMenu as _, IconSized as _, Sizable as _, button, empty_state, icon_button, menu_item,
    popup_menu, switch_only,
};
use au_ui_kit::{IconName, Tokens, UiCx, follow, t};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::PathPromptOptions;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, Length, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px, relative, text,
};

use super::form::{FormEvent, SourceForm};
#[cfg(not(target_family = "wasm"))]
use super::model::{LocalRoot, next_root_id, roots_options};
use super::model::{
    StateTone, capability_labels, display_name, format_last_sync, is_insecure_url, is_opened_files, kind_icon,
    kind_label, parse_roots, reorder_intents, sorted_indices,
};

mod libraries;

enum Panel {
    None,
    PickKind,
    Form {
        form: Entity<SourceForm>,
        _sub: Subscription,
    },
}

struct RemoveConfirm {
    id: SourceId,
    name: SharedString,
}

pub(super) struct SourcesView {
    ui: UiCx,
    panel: Panel,
    confirm_remove: Option<RemoveConfirm>,
    picker_error: Option<SharedString>,
    expanded: Vec<SourceId>,
    libraries: Option<libraries::Picker>,
}

impl SourcesView {
    pub(super) fn new(ui: UiCx, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            follow(&ui.engine.slices().sources, cx, |_: &mut Self, _, _| {});
            Self {
                ui,
                panel: Panel::None,
                confirm_remove: None,
                picker_error: None,
                expanded: Vec::new(),
                libraries: None,
            }
        })
    }

    fn open_add_form(&mut self, kind: SourceKind, window: &mut Window, cx: &mut Context<Self>) {
        let form = SourceForm::new_create(self.ui.clone(), kind, true, window, cx);
        self.show_form(form, window, cx);
    }

    fn open_edit_form(&mut self, config: SourceConfig, window: &mut Window, cx: &mut Context<Self>) {
        if !is_opened_files(&config) {
            let form = SourceForm::new_edit(self.ui.clone(), config, window, cx);
            self.show_form(form, window, cx);
        }
    }

    fn show_form(&mut self, form: Entity<SourceForm>, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_remove = None;
        self.picker_error = None;
        let sub = cx.subscribe_in(
            &form,
            window,
            |view: &mut Self, _, event: &FormEvent, window, cx| match event {
                FormEvent::Saved | FormEvent::Cancelled => {
                    view.panel = Panel::None;
                    cx.notify();
                }
                FormEvent::SwitchToServer => view.open_add_form(SourceKind::Subsonic, window, cx),
            },
        );
        self.panel = Panel::Form { form, _sub: sub };
        cx.notify();
    }

    fn ask_remove(&mut self, id: SourceId, name: SharedString, cx: &mut Context<Self>) {
        self.panel = Panel::None;
        self.confirm_remove = Some(RemoveConfirm { id, name });
        cx.notify();
    }

    fn confirm_remove_now(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.confirm_remove.take() {
            self.ui
                .engine
                .dispatch(Intent::Source(SourceIntent::Remove { id: target.id }));
            cx.notify();
        }
    }

    fn reorder(&mut self, id: SourceId, up: bool, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().sources.borrow().clone();
        for intent in reorder_intents(&slice.sources, id, up) {
            self.ui.engine.dispatch(Intent::Source(intent));
        }
        cx.notify();
    }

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

    fn render_kind_picker(&self, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let choices = [
            (
                "sources-add-local",
                SourceKind::Local,
                "sources.kind-local",
                "sources.kind-local-help",
            ),
            (
                "sources-add-subsonic",
                SourceKind::Subsonic,
                "sources.kind-subsonic",
                "sources.kind-subsonic-help",
            ),
            (
                "sources-add-jellyfin",
                SourceKind::Jellyfin,
                "sources.kind-jellyfin",
                "sources.kind-jellyfin-help",
            ),
            (
                "sources-add-plugin",
                SourceKind::HttpPlugin,
                "sources.kind-plugin",
                "sources.kind-plugin-help",
            ),
        ];
        let mut grid = div().flex().flex_col().gap_2().w_full();
        for (id, kind, title_key, help_key) in choices {
            let title = t!(title_key);
            let help = t!(help_key);
            grid = grid.child(
                Button::new(id)
                    .ghost()
                    .w_full()
                    .h(Length::Auto)
                    .min_h(px(64.0))
                    .px_3()
                    .py_3()
                    .justify_start()
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(tokens.border)
                    .bg(tokens.surface_raised)
                    .accessibility_label(title.clone())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_start()
                            .gap_3()
                            .child(Icon::new(kind_icon(kind)).with_size(px(20.0)).text_color(tokens.accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(tokens.ink)
                                            .child(title),
                                    )
                                    .child(div().text_size(px(12.0)).text_color(tokens.ink_muted).child(help)),
                            ),
                    )
                    .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                        view.open_add_form(kind, window, cx);
                    })),
            );
        }

        div()
            .id("sources-kind-picker")
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(12.0))
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .id("sources-kind-picker-title")
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink)
                                    .child(text!(t!("sources.add-source-title"))),
                            )
                            .child(
                                div()
                                    .id("sources-kind-picker-help")
                                    .text_size(px(12.0))
                                    .text_color(tokens.ink_muted)
                                    .child(text!(t!("sources.choose-kind-help"))),
                            ),
                    )
                    .child(
                        icon_button("sources-kind-picker-close", IconName::Close, t!("sources.form-cancel"))
                            .sized(px(32.0), px(18.0))
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                view.panel = Panel::None;
                                cx.notify();
                            })),
                    ),
            )
            .child(grid)
            .into_any_element()
    }

    fn render_remove_confirm(&self, target: &RemoveConfirm, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let title = t!("sources.remove-title", name = target.name.to_string());
        div()
            .id("sources-remove-confirm")
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(12.0))
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.danger)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        Icon::new(IconName::DangerTriangle)
                            .with_size(px(18.0))
                            .text_color(tokens.danger),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .id("sources-remove-title")
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink)
                                    .child(text!(title)),
                            )
                            .child(
                                div()
                                    .id("sources-remove-help")
                                    .text_size(px(13.0))
                                    .text_color(tokens.ink_muted)
                                    .child(text!(t!("sources.remove-help"))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("sources-remove-cancel", t!("sources.remove-cancel"))
                            .ghost()
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                view.confirm_remove = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        button("sources-remove-confirm-btn", t!("sources.remove-confirm"))
                            .danger()
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                view.confirm_remove_now(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn source_actions(
        &self,
        status: &SourceStatus,
        position: usize,
        total_sources: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = status.config.id;
        let name = display_name(&status.config);
        let opened = is_opened_files(&status.config);
        let indexable = status.capabilities.contains(Capabilities::INDEXABLE) && !opened && status.config.enabled;
        let can_move_up = position > 0;
        let can_move_down = position + 1 < total_sources;

        let switch_label = t!("sources.toggle-label", name = name.to_string());
        let engine_toggle = self.ui.engine.clone();
        let toggle = switch_only(format!("source-toggle-{}", id.0), switch_label, status.config.enabled).on_change(
            move |next: &bool, _, _| {
                engine_toggle.dispatch(Intent::Source(SourceIntent::SetEnabled { id, on: *next }));
            },
        );

        let menu_label = t!("sources.menu-label", name = name.to_string());
        let edit_cfg = status.config.clone();
        let remove_name = name;
        let weak = cx.weak_entity();
        let engine_menu = self.ui.engine.clone();
        let menu = icon_button(format!("source-menu-{}", id.0), IconName::MenuDots, menu_label)
            .sized(px(40.0), px(18.0))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
                let mut menu = popup_menu(menu, window);
                let mut had_items = false;
                if indexable {
                    let e1 = engine_menu.clone();
                    let e2 = engine_menu.clone();
                    menu = menu
                        .item(menu_item(t!("sources.menu-rescan"), IconName::Refresh, move |_, _| {
                            e1.dispatch(Intent::Source(SourceIntent::Rescan { id, full: false }));
                        }))
                        .item(menu_item(
                            t!("sources.menu-full-scan"),
                            IconName::Refresh,
                            move |_, _| {
                                e2.dispatch(Intent::Source(SourceIntent::Rescan { id, full: true }));
                            },
                        ));
                    had_items = true;
                }
                if !opened {
                    let cfg = edit_cfg.clone();
                    let weak_edit = weak.clone();
                    menu = menu.item(menu_item(t!("sources.menu-edit"), IconName::Pen, move |window, cx| {
                        let cfg = cfg.clone();
                        let _ = weak_edit.update(cx, |view, cx| view.open_edit_form(cfg, window, cx));
                    }));
                    had_items = true;
                }
                if can_move_up {
                    let weak_up = weak.clone();
                    menu = menu.item(menu_item(
                        t!("sources.menu-move-up"),
                        IconName::ArrowUp,
                        move |_, cx| {
                            let _ = weak_up.update(cx, |view, cx| view.reorder(id, true, cx));
                        },
                    ));
                    had_items = true;
                }
                if can_move_down {
                    let weak_down = weak.clone();
                    menu = menu.item(menu_item(
                        t!("sources.menu-move-down"),
                        IconName::ArrowDown,
                        move |_, cx| {
                            let _ = weak_down.update(cx, |view, cx| view.reorder(id, false, cx));
                        },
                    ));
                    had_items = true;
                }
                if had_items {
                    menu = menu.separator();
                }
                let weak_remove = weak.clone();
                let remove_name = remove_name.clone();
                menu.item(
                    au_ui_kit::controls::PopupMenuItem::new(t!("sources.menu-remove"))
                        .icon(Icon::new(IconName::TrashBinTrash))
                        .danger()
                        .on_click(move |_, _, cx| {
                            let _ = weak_remove.update(cx, |view, cx| view.ask_remove(id, remove_name.clone(), cx));
                        }),
                )
            });

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(toggle)
            .child(menu)
            .into_any_element()
    }

    fn render_source_card(
        &self,
        status: &SourceStatus,
        position: usize,
        total_sources: usize,
        tokens: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = status.config.id;
        let name = display_name(&status.config);
        let opened = is_opened_files(&status.config);
        let (state_text, tone) = super::model::state_display(status);
        let state_color = match tone {
            StateTone::Muted => tokens.ink_subtle,
            StateTone::Positive => tokens.positive,
            StateTone::Accent => tokens.accent,
            StateTone::Warning => tokens.warning,
            StateTone::Danger => tokens.danger,
        };
        let track_text = t!("sources.track-count", count = status.tracks);
        let enabled = status.config.enabled;
        let expanded = self.expanded.contains(&id);
        let insecure = status.config.base_url.as_deref().is_some_and(is_insecure_url);
        let problem = enabled && (matches!(tone, StateTone::Danger | StateTone::Warning) || insecure);
        let details_label = if expanded {
            t!("sources.hide-details", name = name.to_string())
        } else {
            t!("sources.show-details", name = name.to_string())
        };
        let details = icon_button(
            format!("source-details-{}", id.0),
            if expanded {
                IconName::AltArrowDown
            } else {
                IconName::AltArrowRight
            },
            details_label,
        )
        .sized(px(40.0), px(16.0))
        .aria_expanded(expanded)
        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
            if expanded {
                view.expanded.retain(|item| *item != id);
                if view.libraries.as_ref().is_some_and(|picker| picker.source() == id) {
                    view.libraries = None;
                }
            } else {
                view.expanded.push(id);
            }
            cx.notify();
        }));
        let mut meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .text_size(px(12.0))
            .text_color(tokens.ink_muted)
            .child(
                div()
                    .id(format!("source-state-{}", id.0))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(state_color)
                    .child(div().size(px(6.0)).flex_shrink_0().rounded_full().bg(state_color))
                    .child(text!(state_text)),
            )
            .child(div().id(format!("source-tracks-{}", id.0)).child(text!(track_text)));
        if enabled && insecure && !expanded {
            meta = meta.child(div().text_color(tokens.warning).child(text!(t!("sources.unencrypted"))));
        }
        let title = div()
            .flex_1()
            .min_w(px(124.0))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .id(format!("source-name-{}", id.0))
                    .truncate()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if enabled { tokens.ink } else { tokens.ink_muted })
                    .child(text!(name)),
            )
            .child(meta);
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .w_full()
            .child(details)
            .child(
                Icon::new(kind_icon(status.config.kind))
                    .with_size(px(18.0))
                    .text_color(if enabled { tokens.accent } else { tokens.ink_subtle }),
            )
            .child(title);
        if enabled && matches!(status.state, SourceState::Syncing { .. }) {
            let engine = self.ui.engine.clone();
            row = row.child(
                button(format!("source-cancel-scan-{}", id.0), t!("sources.cancel-scan"))
                    .ghost()
                    .small()
                    .on_click(move |_, _, _| {
                        engine.dispatch(Intent::Source(SourceIntent::CancelScan { id }));
                    }),
            );
        } else if problem && !opened {
            let cfg = status.config.clone();
            let action = if matches!(status.state, SourceState::NeedsLogin) {
                t!("sources.sign-in")
            } else {
                t!("sources.fix")
            };
            row = row.child(button(format!("source-fix-{}", id.0), action).on_click(
                cx.listener(move |view, _: &ClickEvent, window, cx| view.open_edit_form(cfg.clone(), window, cx)),
            ));
        }
        let mut card = div()
            .id(format!("source-card-{}", id.0))
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .px_2()
            .py_2()
            .rounded(px(12.0))
            .bg(if enabled { tokens.surface } else { tokens.background })
            .child(row.child(self.source_actions(status, position, total_sources, cx)));
        if enabled
            && let SourceState::Syncing {
                done,
                total: Some(total),
            } = status.state
            && total > 0
        {
            let ratio = (done as f32 / total as f32).clamp(0.0, 1.0);
            card = card.child(
                div()
                    .w_full()
                    .h(px(3.0))
                    .rounded_full()
                    .bg(tokens.surface_raised)
                    .child(
                        div()
                            .h_full()
                            .w(relative(ratio))
                            .rounded_full()
                            .bg(tokens.accent_fill()),
                    ),
            );
        }
        if expanded {
            let kind = if opened {
                t!("sources.opened-files-help")
            } else {
                kind_label(status.config.kind)
            };
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_3()
                    .pb_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(kind))
                            .child(text!(format_last_sync(status.last_sync_at))),
                    )
                    .child(self.render_source_details(status, opened, tokens, cx)),
            );
        }
        card.into_any_element()
    }

    fn render_source_details(
        &self,
        status: &SourceStatus,
        opened: bool,
        tokens: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = status.config.id;
        #[cfg(target_family = "wasm")]
        let _ = (cx, opened);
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
                            .sized(px(24.0), px(14.0))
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

impl Render for SourcesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().sources.borrow().clone();
        let order = sorted_indices(&slice.sources);
        let compact = f32::from(window.viewport_size().width) < 560.0;

        let add_button = button("sources-add-button", t!("sources.add-source"))
            .primary()
            .icon(Icon::new(IconName::Add))
            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                view.confirm_remove = None;
                view.picker_error = None;
                view.panel = Panel::PickKind;
                cx.notify();
            }));

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id("sources-page-title")
                            .text_size(px(28.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink)
                            .child(text!(t!("sources.page-title"))),
                    )
                    .child(
                        div()
                            .id("sources-page-subtitle")
                            .text_size(px(14.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(t!("sources.page-subtitle"))),
                    ),
            )
            .child(add_button);

        let mut body = div()
            .w_full()
            .max_w(px(1000.0))
            .flex()
            .flex_col()
            .gap_2()
            .child(header.pb_4());

        if let Some(error) = &self.picker_error {
            body = body.child(
                div()
                    .id("sources-picker-error")
                    .text_size(px(12.0))
                    .text_color(tokens.danger)
                    .child(text!(error.clone())),
            );
        }

        match &self.panel {
            Panel::None => {}
            Panel::PickKind => {
                body = body.child(self.render_kind_picker(tokens, cx));
            }
            Panel::Form { form, .. } => {
                body = body.child(form.clone());
            }
        }

        if let Some(confirm) = &self.confirm_remove {
            body = body.child(self.render_remove_confirm(confirm, tokens, cx));
        }

        if order.is_empty() && matches!(self.panel, Panel::None) {
            body = body.child(
                div().h(px(300.0)).child(
                    empty_state(IconName::Server, t!("sources.empty-title"), t!("sources.empty-help")).action(
                        button("sources-empty-add", t!("sources.add-source"))
                            .primary()
                            .icon(Icon::new(IconName::Add))
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                view.panel = Panel::PickKind;
                                cx.notify();
                            })),
                    ),
                ),
            );
        } else {
            let total = order.len();
            for (pos, idx) in order.into_iter().enumerate() {
                body = body.child(self.render_source_card(&slice.sources[idx], pos, total, tokens, cx));
            }
        }

        div()
            .id("sources-page")
            .size_full()
            .overflow_y_scroll()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .px(px(if compact { 12.0 } else { 24.0 }))
            .py_6()
            .child(body)
    }
}
