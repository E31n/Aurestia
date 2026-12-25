//! The mixes page: a calm grid of cover collages with why each mix is here and one-press play.

use au_contracts::engine::{Intent, MixCard, MixKind, PlayTarget, Query, QueryResult, QueueIntent, Start};
use au_contracts::ids::CoverId;
use au_contracts::nav::Route;
use au_ui_kit::controls::{ButtonVariants as _, IconName, IconSized as _, empty_state, icon_button, skeleton};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, TestSupportExt as _, Window, div, px, text,
};

use crate::tracks::ui::{FocusPool, page_header};

use super::{DiscoverTab, discover_tabs};

pub(super) fn open(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| MixesView::new(ui, cx)).into()
}

struct MixesView {
    ui: UiCx,
    cards: Option<Vec<MixCard>>,
    revision: u64,
    generation: u64,
    focus: FocusPool,
    _task: Option<Task<()>>,
}

impl MixesView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let mut view = Self {
            ui,
            cards: None,
            revision,
            generation: 0,
            focus: FocusPool::default(),
            _task: None,
        };
        let slice = view.ui.engine.slices().library.clone();
        follow(&slice, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                view.load(cx);
            }
        });
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Mixes).await;
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                match answer {
                    Ok(QueryResult::Mixes(list)) => view.cards = Some(list),
                    Ok(_) | Err(_) => {
                        if view.cards.is_none() {
                            view.cards = Some(Vec::new());
                        }
                    }
                }
                cx.notify();
            });
        });
        self._task = Some(task);
    }

    fn play(&self, kind: MixKind) {
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Mix(kind),
            start: Start::First,
            shuffle: None,
        }));
    }
}

impl Render for MixesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let subtitle = match &self.cards {
            Some(list) if !list.is_empty() => t!("discover.mixes-count", count = list.len()),
            _ => t!("discover.mixes-subtitle"),
        };
        if let Some(list) = &self.cards {
            self.focus.ensure(list.len(), cx);
        }
        let body: AnyElement = match &self.cards {
            None => loading_grid(),
            Some(list) if list.is_empty() => empty_state(
                IconName::MagicWand2,
                t!("discover.mixes-empty-title"),
                t!("discover.mixes-empty-help"),
            )
            .into_any_element(),
            Some(list) => {
                let mut grid = h_flex().w_full().flex_wrap().items_stretch().gap_4().p(px(2.0));
                for (index, card) in list.iter().enumerate() {
                    let focus = self.focus.get(index).clone();
                    grid = grid.child(self.mix_card(index, card, focus, &tokens, window, cx));
                }
                div()
                    .id("mixes-scroll")
                    .relative()
                    .size_full()
                    .overflow_y_scroll()
                    .child(grid)
                    .into_any_element()
            }
        };

        v_flex()
            .size_full()
            .gap_5()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(discover_tabs(DiscoverTab::Mixes, &self.ui, &tokens))
            .child(page_header(t!("discover.mixes-title"), subtitle))
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}

impl MixesView {
    fn mix_card(
        &self,
        index: usize,
        card: &MixCard,
        focus: FocusHandle,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = mix_title(card.kind);
        let reason = mix_reason(card.kind, card.because.as_deref());
        let songs = t!("kit.songs", count = card.count);
        let label = format!("{title} — {reason}, {songs}");
        let kind = card.kind;
        let click_focus = focus.clone();
        let check_focus = focus.clone();
        let play_engine = self.ui.engine.clone();
        let play_button = icon_button(
            ("mix-play-button", index),
            IconName::Play,
            t!("discover.mix-play", name = title.to_string()),
        )
        .primary()
        .sized(px(32.0), px(16.0))
        .on_click(move |_: &ClickEvent, _, cx| {
            cx.stop_propagation();
            play_engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Mix(kind),
                start: Start::First,
                shuffle: None,
            }));
        });
        let play_wrap = div()
            .id(("mix-play", index))
            .test_support()
            .flex_shrink_0()
            .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
            .child(play_button);

        let mut tile = v_flex()
            .id(("mix-card", index))
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(SharedString::from(label))
            .track_focus(&focus)
            .tab_index(0)
            .w(px(220.0))
            .p_3()
            .gap_3()
            .rounded(px(12.0))
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.border)
            .hover(|style| style.bg(tokens.surface_raised))
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                window.focus(&click_focus, cx);
                view.play(kind);
            }))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if key == "enter" || space {
                    view.play(kind);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(mix_collage(&card.covers, 196.0))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(id = ("mix-title", index), title)),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("mix-reason", index), reason)),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_1()
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_subtle)
                            .child(text!(id = ("mix-count", index), songs)),
                    )
                    .child(play_wrap),
            );
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            tile = tile.focus_ring_style(window, cx);
        }
        tile.into_any_element()
    }
}

fn mix_title(kind: MixKind) -> SharedString {
    match kind {
        MixKind::SongRadio { .. } => t!("discover.mix-song-radio"),
        MixKind::VibeRadio { .. } => t!("discover.mix-vibe-radio"),
        MixKind::ForgottenFavorites => t!("discover.mix-forgotten-favorites"),
        MixKind::RecentlyAdded => t!("discover.mix-recently-added"),
        MixKind::OnThisDay => t!("discover.mix-on-this-day"),
        MixKind::MostPlayed => t!("discover.mix-most-played"),
        _ => t!("discover.mix-fallback"),
    }
}

fn mix_reason(kind: MixKind, because: Option<&str>) -> SharedString {
    if let Some(name) = because.map(str::trim).filter(|name| !name.is_empty()) {
        return t!("discover.because-you-like", name = name.to_owned());
    }
    match kind {
        MixKind::SongRadio { .. } => t!("discover.mix-song-radio-why"),
        MixKind::VibeRadio { .. } => t!("discover.mix-vibe-radio-why"),
        MixKind::ForgottenFavorites => t!("discover.mix-forgotten-favorites-why"),
        MixKind::RecentlyAdded => t!("discover.mix-recently-added-why"),
        MixKind::OnThisDay => t!("discover.mix-on-this-day-why"),
        MixKind::MostPlayed => t!("discover.mix-most-played-why"),
        _ => t!("discover.mix-fallback-why"),
    }
}

fn mix_collage(covers: &[CoverId], size: f32) -> AnyElement {
    let px_size = px(size);
    match covers.len() {
        0 => cover(None, px_size).into_any_element(),
        1 => cover(Some(covers[0]), px_size).into_any_element(),
        _ => {
            let tile = px(((size - 4.0) / 2.0).max(1.0));
            let slots = [
                Some(covers[0]),
                covers.get(1).copied(),
                covers.get(2).copied(),
                covers.get(3).copied(),
            ];
            v_flex()
                .w(px_size)
                .h(px_size)
                .flex_shrink_0()
                .gap(px(4.0))
                .child(collage_row(slots[0], slots[1], tile))
                .child(collage_row(slots[2], slots[3], tile))
                .into_any_element()
        }
    }
}

fn collage_row(first: Option<CoverId>, second: Option<CoverId>, tile: gpui_kit::Pixels) -> impl IntoElement {
    h_flex()
        .gap(px(4.0))
        .child(cover(first, tile))
        .child(cover(second, tile))
}

fn loading_grid() -> AnyElement {
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_4()
        .children((0..4).map(|_| {
            v_flex()
                .w(px(220.0))
                .p_3()
                .gap_3()
                .rounded(px(12.0))
                .child(skeleton(px(196.0), px(196.0)))
                .child(skeleton(px(140.0), px(14.0)))
                .child(skeleton(px(176.0), px(12.0)))
        }))
        .into_any_element()
}
