//! The All lobbies page: every saved lobby as a calm 16:10 miniature card.

mod card;
mod mini;
mod share;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{HomeIntent, HomeSlice, Intent, Query, QueryResult};
use au_contracts::home::{HomeDoc, LobbyPreview, PresetSummary};
use au_contracts::ids::{CoverId, PresetId};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::backdrop::veil;
use au_ui_kit::controls::{ButtonVariants as _, Sizable as _, button, empty_state, field_state};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{
    AppContext as _,
    AnyElement, Context, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    Window, div, px, text,
};

use self::card::{Card, columns_for, id_eq};

const UNDO_WINDOW: Duration = Duration::from_secs(6);

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Customise, |_, ui, window, cx| {
        cx.new(|cx| Lobbies::new(ui, window, cx)).into()
    });
}

pub(super) enum Preview {
    Loading,
    Ready(Arc<LobbyPreview>),
    Failed(String),
}

struct PendingDelete {
    preset: PresetId,
    name: String,
    _timer: Task<()>,
}

pub(super) struct Lobbies {
    pub(super) ui: UiCx,
    presets: Vec<PresetSummary>,
    active_doc: Arc<HomeDoc>,
    cover: Option<CoverId>,
    previews: HashMap<PresetId, Preview>,
    queries: HashMap<PresetId, Task<()>>,
    focus_cards: HashMap<PresetId, FocusHandle>,
    focus_groups: HashMap<PresetId, FocusHandle>,
    hovered: Option<PresetId>,
    renaming: Option<PresetId>,
    rename_input: Entity<InputState>,
    pending_delete: Option<PendingDelete>,
    notice: Option<SharedString>,
    #[cfg(not(target_family = "wasm"))]
    _share: Option<Task<()>>,
    _rename_sub: Subscription,
}

impl Lobbies {
    fn new(ui: UiCx, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rename_input = field_state(t!("customise.rename-label"), window, cx);
        let rename_sub = cx.subscribe(&rename_input, |view: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.save_rename(cx);
            }
        });
        let slices = ui.engine.slices();
        let initial_home = slices.home.borrow().clone();
        let cover = slices.playback.borrow().track.as_ref().and_then(|t| t.cover);
        let home_rx = slices.home.clone();
        let playback_rx = slices.playback.clone();

        follow(&home_rx, cx, |view: &mut Self, slice, cx| {
            view.apply_home(slice, cx);
        });
        follow(&playback_rx, cx, |view: &mut Self, slice, _| {
            view.cover = slice.track.as_ref().and_then(|t| t.cover);
        });

        cx.on_release(|view: &mut Self, _| {
            if let Some(pending) = view.pending_delete.take() {
                view.ui
                    .engine
                    .dispatch(Intent::Home(HomeIntent::Delete { preset: pending.preset }));
            }
        })
        .detach();

        let mut view = Self {
            ui,
            presets: initial_home.presets.clone(),
            active_doc: initial_home.doc.clone(),
            cover,
            previews: HashMap::new(),
            queries: HashMap::new(),
            focus_cards: HashMap::new(),
            focus_groups: HashMap::new(),
            hovered: None,
            renaming: None,
            rename_input,
            pending_delete: None,
            notice: None,
            #[cfg(not(target_family = "wasm"))]
            _share: None,
            _rename_sub: rename_sub,
        };
        let ids: Vec<PresetId> = view.presets.iter().map(|p| p.id).collect();
        for id in ids {
            view.fetch_preview(id, cx);
        }
        view
    }

    fn apply_home(&mut self, home: Arc<HomeSlice>, cx: &mut Context<Self>) {
        let old_presets = std::mem::replace(&mut self.presets, home.presets.clone());
        let doc_changed = home.doc != self.active_doc;
        if doc_changed {
            self.active_doc = home.doc.clone();
        }
        let presets_changed = self.presets != old_presets;
        if !presets_changed && !doc_changed {
            return;
        }
        self.previews
            .retain(|id, _| self.presets.iter().any(|preset| preset.id == *id));
        self.queries
            .retain(|id, _| self.presets.iter().any(|preset| preset.id == *id));
        self.focus_cards
            .retain(|id, _| self.presets.iter().any(|preset| preset.id == *id));
        self.focus_groups
            .retain(|id, _| self.presets.iter().any(|preset| preset.id == *id));
        if let Some(id) = self.hovered
            && !self.presets.iter().any(|preset| preset.id == id)
        {
            self.hovered = None;
        }
        if let Some(id) = self.renaming
            && !self.presets.iter().any(|preset| preset.id == id)
        {
            self.renaming = None;
        }

        let to_fetch: Vec<PresetId> = self
            .presets
            .iter()
            .filter(|preset| {
                let missing = !self.previews.contains_key(&preset.id);
                let changed = old_presets.iter().find(|old| old.id == preset.id) != Some(*preset);
                missing || changed || (doc_changed && preset.active)
            })
            .map(|preset| preset.id)
            .collect();
        for id in to_fetch {
            self.fetch_preview(id, cx);
        }
    }

    fn fetch_preview(&mut self, preset: PresetId, cx: &mut Context<Self>) {
        self.previews.entry(preset).or_insert(Preview::Loading);
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Lobby { preset }).await;
            let _ = view.update(cx, |this, cx| {
                let next = match answer {
                    Ok(QueryResult::Lobby(preview)) => Preview::Ready(Arc::new(*preview)),
                    Ok(_) => Preview::Failed("unexpected answer".to_owned()),
                    Err(error) => Preview::Failed(error.message),
                };
                this.previews.insert(preset, next);
                cx.notify();
            });
        });
        self.queries.insert(preset, task);
    }

    fn go_home(&self, cx: &mut Context<Self>) {
        self.ui.nav.go(
            Route {
                kind: RouteKind::Home,
                id: None,
                text: None,
            },
            cx,
        );
    }

    pub(super) fn open(&self, preset: PresetId, cx: &mut Context<Self>) {
        self.ui
            .engine
            .dispatch(Intent::Home(HomeIntent::Apply { preset }));
        self.go_home(cx);
    }

    fn create_new(&self, cx: &mut Context<Self>) {
        let name = t!("customise.default-name").to_string();
        self.ui.engine.dispatch(Intent::Home(HomeIntent::SaveAs { name }));
        self.go_home(cx);
    }

    pub(super) fn duplicate(&self, preset: PresetId, name: &str, _cx: &mut Context<Self>) {
        self.ui
            .engine
            .dispatch(Intent::Home(HomeIntent::Apply { preset }));
        self.ui.engine.dispatch(Intent::Home(HomeIntent::SaveAs {
            name: format!("{name} 2"),
        }));
    }

    pub(super) fn begin_rename(&mut self, preset: PresetId, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = Some(preset);
        let value = name.to_owned();
        self.rename_input
            .update(cx, |state, cx| state.set_value(value, window, cx));
        let handle = self.rename_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn save_rename(&mut self, cx: &mut Context<Self>) {
        let Some(preset) = self.renaming.take() else {
            return;
        };
        let name = self.rename_input.read(cx).value().trim().to_owned();
        let unchanged = self
            .presets
            .iter()
            .find(|item| item.id == preset)
            .is_some_and(|item| item.name == name);
        if !name.is_empty() && !unchanged {
            self.ui
                .engine
                .dispatch(Intent::Home(HomeIntent::Rename { preset, name }));
        }
        cx.notify();
    }

    pub(super) fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = None;
        cx.notify();
    }

    pub(super) fn request_delete(&mut self, preset: PresetId, name: String, cx: &mut Context<Self>) {
        if let Some(previous) = self.pending_delete.take() {
            self.ui
                .engine
                .dispatch(Intent::Home(HomeIntent::Delete { preset: previous.preset }));
        }
        let timer = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(UNDO_WINDOW).await;
            let _ = view.update(cx, |this, cx| {
                if this.pending_delete.as_ref().is_some_and(|p| p.preset == preset) {
                    this.pending_delete = None;
                    this.ui
                        .engine
                        .dispatch(Intent::Home(HomeIntent::Delete { preset }));
                    cx.notify();
                }
            });
        });
        self.pending_delete = Some(PendingDelete {
            preset,
            name,
            _timer: timer,
        });
        if self.hovered == Some(preset) {
            self.hovered = None;
        }
        if self.renaming == Some(preset) {
            self.renaming = None;
        }
        cx.notify();
    }

    fn undo_delete(&mut self, cx: &mut Context<Self>) {
        self.pending_delete = None;
        cx.notify();
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn share(&mut self, preset: PresetId, name: &str, cx: &mut Context<Self>) {
        self.notice = None;
        let engine = self.ui.engine.clone();
        self._share = Some(share::start(engine, preset, name.to_owned(), cx));
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn set_notice(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.notice = Some(message);
        cx.notify();
    }

    pub(super) fn set_hovered(&mut self, preset: PresetId, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            if self.hovered != Some(preset) {
                self.hovered = Some(preset);
                cx.notify();
            }
        } else if self.hovered == Some(preset) {
            self.hovered = None;
            cx.notify();
        }
    }

    fn focus_handles(&mut self, id: PresetId, cx: &mut Context<Self>) -> (FocusHandle, FocusHandle) {
        let group = self
            .focus_groups
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(false))
            .clone();
        let card = self
            .focus_cards
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        (group, card)
    }
}

impl Render for Lobbies {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let cols = columns_for(window.viewport_size().width);
        let pending_id = self.pending_delete.as_ref().map(|p| p.preset);
        let visible: Vec<PresetSummary> = self
            .presets
            .iter()
            .filter(|preset| pending_id != Some(preset.id))
            .cloned()
            .collect();
        let visible_count = visible.len();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .text_size(px(24.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink)
                    .child(text!(id = "lobbies-title", t!("customise.title"))),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .debug_selector(|| "lobbies-new".to_owned())
                    .child(
                        button("lobbies-new-btn", t!("customise.new"))
                            .ghost()
                            .small()
                            .rounded(px(12.0))
                            .border_1()
                            .border_color(tokens.sheet_edge)
                            .icon(Icon::new(IconName::Add))
                            .on_click(cx.listener(|view, _, _, cx| view.create_new(cx))),
                    ),
            );

        let body: AnyElement = if visible.is_empty() {
            empty_state(IconName::Layers, t!("customise.empty-title"), t!("customise.empty-help")).into_any_element()
        } else {
            let mut rows = v_flex().w_full().gap(px(24.0));
            for chunk in visible.chunks(cols) {
                let mut row = h_flex().w_full().items_start().gap(px(24.0));
                for preset in chunk {
                    let (group_focus, card_focus) = self.focus_handles(preset.id, cx);
                    let card = Card {
                        preset,
                        preview: self.previews.get(&preset.id),
                        cover_id: self.cover,
                        can_delete: !preset.builtin && visible_count > 1,
                        hovered: id_eq(self.hovered, preset.id),
                        renaming: id_eq(self.renaming, preset.id),
                        rename_input: &self.rename_input,
                        group_focus,
                        card_focus,
                        tokens,
                    };
                    row = row.child(self.draw_card(card, window, cx));
                }
                for _ in chunk.len()..cols {
                    row = row.child(div().flex_1().min_w_0());
                }
                rows = rows.child(row);
            }
            div()
                .id("lobbies-scroll")
                .size_full()
                .overflow_y_scroll()
                .pt(px(2.0))
                .child(rows)
                .into_any_element()
        };

        let mut page = v_flex()
            .relative()
            .size_full()
            .p(px(24.0))
            .gap(px(24.0))
            .text_color(tokens.ink)
            .child(veil())
            .child(div().relative().w_full().child(header))
            .child(div().relative().flex_1().min_h_0().w_full().child(body));

        if let Some(pending) = &self.pending_delete {
            let message = t!("customise.deleted", name = pending.name.as_str());
            page = page.child(
                div().relative().w_full().flex().justify_center().child(
                    h_flex()
                        .id("lobbies-undo-bar")
                        .debug_selector(|| "lobbies-undo-bar".to_owned())
                        .items_center()
                        .gap_3()
                        .px(px(16.0))
                        .py(px(8.0))
                        .rounded(px(12.0))
                        .bg(tokens.sheet_strong)
                        .border_1()
                        .border_color(tokens.sheet_edge)
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(tokens.ink)
                                .child(text!(id = "lobbies-deleted-text", message)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .debug_selector(|| "lobbies-undo".to_owned())
                                .child(
                                    button("lobbies-undo-btn", t!("customise.undo"))
                                        .ghost()
                                        .small()
                                        .rounded(px(12.0))
                                        .icon(Icon::new(IconName::UndoLeft))
                                        .on_click(cx.listener(|view, _, _, cx| view.undo_delete(cx))),
                                ),
                        ),
                ),
            );
        } else if let Some(notice) = &self.notice {
            page = page.child(
                div()
                    .relative()
                    .w_full()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = "lobbies-notice", notice.clone())),
            );
        }

        page
    }
}
