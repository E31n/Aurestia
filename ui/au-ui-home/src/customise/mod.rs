//! The All lobbies page: every saved lobby as a calm 16:10 miniature card.

mod card;
#[cfg(not(target_family = "wasm"))]
mod import;
mod mini;
mod share;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{HomeIntent, HomeSlice, Intent, Query, QueryResult};
use au_contracts::home::PresetSummary;
use au_contracts::ids::{CoverId, PresetId};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, Sizable as _, button, empty_state, field_state};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, Window, div, px, text,
};

use self::card::{Card, columns_for};
#[cfg(not(target_family = "wasm"))]
pub use self::import::{is_lobby, open_lobby};

const UNDO_WINDOW: Duration = Duration::from_secs(6);

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Customise, |_, ui, window, cx| {
        cx.new(|cx| Lobbies::new(ui, window, cx)).into()
    });
}

enum Preview {
    Ready(Rc<mini::Mini>),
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
    columns: usize,
    _playback: Task<()>,
    cover: Option<CoverId>,
    previews: HashMap<PresetId, Preview>,
    queries: HashMap<PresetId, Task<()>>,
    focus_cards: HashMap<PresetId, FocusHandle>,
    focus_groups: HashMap<PresetId, FocusHandle>,
    renaming: Option<PresetId>,
    rename_input: Entity<InputState>,
    pending_delete: Option<PendingDelete>,
    notice: Option<SharedString>,
    #[cfg(not(target_family = "wasm"))]
    _share: Option<Task<()>>,
    #[cfg(not(target_family = "wasm"))]
    import: import::Import,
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
        follow(&slices.home, cx, |view: &mut Self, slice, _| view.apply_home(&slice));
        follow(&slices.theme, cx, |view: &mut Self, _, _| view.previews.clear());
        let mut playback = slices.playback.clone();
        let watch = cx.spawn(async move |view, cx| {
            let mut last = cover;
            while playback.changed().await.is_ok() {
                let next = playback
                    .borrow_and_update()
                    .track
                    .as_ref()
                    .and_then(|track| track.cover);
                if last == next {
                    continue;
                }
                last = next;
                if view
                    .update(cx, |this: &mut Self, cx| {
                        this.cover = next;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        cx.on_release(|view: &mut Self, _| {
            if let Some(pending) = view.pending_delete.take() {
                view.ui
                    .engine
                    .dispatch(Intent::Home(HomeIntent::Delete { preset: pending.preset }));
            }
        })
        .detach();

        #[cfg(not(target_family = "wasm"))]
        {
            cx.observe_global::<import::Opened>(Self::take_opened).detach();
            cx.defer_in(window, |view, _, cx| view.take_opened(cx));
        }

        Self {
            ui,
            presets: initial_home.presets.clone(),
            columns: columns_for(window.viewport_size().width),
            _playback: watch,
            cover,
            previews: HashMap::new(),
            queries: HashMap::new(),
            focus_cards: HashMap::new(),
            focus_groups: HashMap::new(),
            renaming: None,
            rename_input,
            pending_delete: None,
            notice: None,
            #[cfg(not(target_family = "wasm"))]
            _share: None,
            #[cfg(not(target_family = "wasm"))]
            import: import::Import::default(),
            _rename_sub: rename_sub,
        }
    }

    fn apply_home(&mut self, home: &HomeSlice) {
        #[cfg(not(target_family = "wasm"))]
        self.import.receive(home.pending_import.as_ref());
        // The current picture can finish loading without a document change.
        if let Some(active) = home.presets.iter().find(|p| p.active) {
            self.previews.remove(&active.id);
        }
        if self.presets == home.presets {
            return;
        }
        let unchanged = |id: &PresetId| home.presets.iter().any(|p| p.id == *id && self.presets.contains(p));
        self.previews.retain(|id, _| unchanged(id));
        self.queries.retain(|id, _| unchanged(id));
        self.presets.clone_from(&home.presets);
        self.focus_cards
            .retain(|id, _| self.presets.iter().any(|preset| preset.id == *id));
        self.focus_groups
            .retain(|id, _| self.presets.iter().any(|preset| preset.id == *id));
        if let Some(id) = self.renaming
            && !self.presets.iter().any(|preset| preset.id == id)
        {
            self.renaming = None;
        }
    }

    fn visibility(&mut self, preset: PresetId, visible: bool, cx: &mut Context<Self>) {
        if !visible {
            self.previews.remove(&preset);
            self.queries.remove(&preset);
            return;
        }
        if self.previews.contains_key(&preset) || self.queries.contains_key(&preset) {
            return;
        }
        if self.presets.iter().any(|p| p.id == preset && p.active) {
            let home = self.ui.engine.slices().home.borrow().clone();
            self.previews
                .insert(preset, Preview::Ready(mini::Mini::new(home, &self.ui)));
            cx.notify();
            return;
        }
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Lobby { preset }).await;
            let _ = view.update(cx, |this, cx| {
                let next = match answer {
                    Ok(QueryResult::Lobby(preview)) => {
                        let home = HomeSlice {
                            doc: Arc::new(preview.doc),
                            scene: preview.scene,
                            hero: preview.hero,
                            skins: this.ui.engine.slices().home.borrow().skins.clone(),
                            ..HomeSlice::default()
                        };
                        Preview::Ready(mini::Mini::new(Arc::new(home), &this.ui))
                    }
                    Ok(_) => Preview::Failed(t!("customise.unavailable").to_string()),
                    Err(error) => Preview::Failed(error.message),
                };
                this.queries.remove(&preset);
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

    pub(super) fn open(&mut self, preset: PresetId, cx: &mut Context<Self>) {
        if matches!(self.previews.get(&preset), Some(Preview::Failed(_))) {
            self.previews.remove(&preset);
            self.visibility(preset, true, cx);
            cx.notify();
            return;
        }
        self.ui.engine.dispatch(Intent::Home(HomeIntent::Apply { preset }));
        self.go_home(cx);
    }

    fn create_new(&self, cx: &mut Context<Self>) {
        let name = t!("customise.default-name").to_string();
        self.ui.engine.dispatch(Intent::Home(HomeIntent::SaveAs { name }));
        self.go_home(cx);
    }

    pub(super) fn duplicate(&self, preset: PresetId, name: &str, _cx: &mut Context<Self>) {
        self.ui.engine.dispatch(Intent::Home(HomeIntent::Apply { preset }));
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
            self.ui.engine.dispatch(Intent::Home(HomeIntent::Delete {
                preset: previous.preset,
            }));
        }
        let timer = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(UNDO_WINDOW).await;
            let _ = view.update(cx, |this, cx| {
                if this.pending_delete.as_ref().is_some_and(|p| p.preset == preset) {
                    this.pending_delete = None;
                    this.ui.engine.dispatch(Intent::Home(HomeIntent::Delete { preset }));
                    cx.notify();
                }
            });
        });
        self.pending_delete = Some(PendingDelete {
            preset,
            name,
            _timer: timer,
        });
        self.previews.remove(&preset);
        self.queries.remove(&preset);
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

    fn focus_handles(&mut self, id: PresetId, cx: &mut Context<Self>) -> (FocusHandle, FocusHandle) {
        let group = self
            .focus_groups
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(false))
            .clone();
        let card = self.focus_cards.entry(id).or_insert_with(|| cx.focus_handle()).clone();
        (group, card)
    }
}

impl Render for Lobbies {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        #[cfg(not(target_family = "wasm"))]
        if let Some(review) = self.review(cx) {
            return review;
        }
        let cols = self.columns;
        let page_handle = cx.weak_entity();
        let pending_id = self.pending_delete.as_ref().map(|p| p.preset);
        let visible: Vec<PresetSummary> = self
            .presets
            .iter()
            .filter(|preset| pending_id != Some(preset.id))
            .cloned()
            .collect();
        let visible_count = visible.len();

        let tools = h_flex().items_center().gap_2();
        #[cfg(not(target_family = "wasm"))]
        let tools = tools.child(
            div().debug_selector(|| "lobbies-import".into()).child(
                button("import-pack", t!("customise.import"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|page, _, _, cx| page.choose_pack(cx))),
            ),
        );
        let tools = tools.child(
            div().flex_shrink_0().debug_selector(|| "lobbies-new".to_owned()).child(
                button("lobbies-new-btn", t!("customise.new"))
                    .ghost()
                    .small()
                    .rounded(px(12.0))
                    .icon(Icon::new(IconName::Add))
                    .on_click(cx.listener(|view, _, _, cx| view.create_new(cx))),
            ),
        );

        let header = h_flex()
            .flex_shrink_0()
            .w_full()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink)
                    .child(text!(id = "lobbies-title", t!("customise.title"))),
            )
            .child(tools);

        let body: AnyElement = if visible.is_empty() {
            empty_state(
                IconName::Layers,
                t!("customise.empty-title"),
                t!("customise.empty-help"),
            )
            .into_any_element()
        } else {
            let mut rows = v_flex().w_full().gap_4().flex_shrink_0();
            for builtin in [false, true] {
                let group: Vec<_> = visible.iter().filter(|p| p.builtin == builtin).collect();
                if group.is_empty() {
                    continue;
                }
                let title = if builtin {
                    t!("customise.built-in")
                } else {
                    t!("customise.yours")
                };
                rows = rows.child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_muted)
                        .child(text!(id = ("lobbies-group", usize::from(builtin)), title)),
                );
                for chunk in group.chunks(cols) {
                    let mut row = h_flex().w_full().items_start().gap(px(24.0));
                    for preset in chunk {
                        let (group_focus, card_focus) = self.focus_handles(preset.id, cx);
                        let card = Card {
                            preset,
                            preview: self.previews.get(&preset.id),
                            cover_id: self.cover,
                            can_delete: !preset.builtin && visible_count > 1,
                            renaming: self.renaming == Some(preset.id),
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
                    rows = rows.child(row.flex_shrink_0());
                }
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
            .p_6()
            .gap_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .on_children_prepainted(move |children, _, cx| {
                let Some(header) = children.first() else { return };
                let count = columns_for(header.size.width);
                if count != cols {
                    let _ = page_handle.update(cx, |view, cx| {
                        view.columns = count;
                        cx.notify();
                    });
                }
            })
            .child(div().relative().w_full().child(header))
            .child(div().relative().flex_1().min_h_0().w_full().child(body));

        #[cfg(not(target_family = "wasm"))]
        if let Some(leftover) = self.leftover(cx) {
            page = page.child(div().relative().w_full().flex().justify_center().child(leftover));
        }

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

        page.into_any_element()
    }
}
