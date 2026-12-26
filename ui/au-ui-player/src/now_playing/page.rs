//! The calm Now Playing page: cover and simple controls, with Lyrics or Queue opening in a frosted panel beside it.

use std::sync::Arc;

use au_contracts::engine::{Bookmark, PlayStatus, PlaybackSlice, RepeatMode, ShuffleMode};
use au_contracts::model::Track;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::backdrop::{self, FrostLevel, frosted, veil};
use au_ui_kit::controls::{ButtonVariants, IconSized as _, Sizable as _, SliderState, button, icon_button};
use au_ui_kit::cover::cover;
use au_ui_kit::{IconName, Tokens, UiCx, t};
use gpui_kit::base::LayoutDirection;
use gpui_kit::{
    AnyElement, AnyView, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Render, Styled as _, TestSupportExt as _, WeakEntity, Window, div, px, text,
};

use super::NowPlaying;
use super::layout::{BackgroundMode, Config, Hidden, Panel, SeekStyle};
use super::metrics::{controls_width_px, cover_px, measure_title, play_radius, song_reveal, title_px};
use crate::nerds;

/// Everything one frame of the page is built from.
pub(super) struct Page {
    pub(super) tokens: Tokens,
    pub(super) ui: UiCx,
    pub(super) seek: Entity<SliderState>,
    pub(super) volume: Entity<SliderState>,
    pub(super) weak: WeakEntity<NowPlaying>,
    pub(super) track: Track,
    pub(super) slice: Arc<PlaybackSlice>,
    pub(super) shuffle: ShuffleMode,
    pub(super) repeat: RepeatMode,
    pub(super) position: u32,
    pub(super) trimming: Option<super::trim::Trimming>,
    pub(super) bookmarks: Vec<Bookmark>,
    pub(super) waveform: Option<Arc<[u8]>>,
    pub(super) config: Config,
    pub(super) slot: Option<AnyView>,
    pub(super) split: bool,
    pub(super) slide: f32,
    pub(super) alpha: f32,
    pub(super) play_radius: f32,
    pub(super) line: String,
    pub(super) phone: bool,
    pub(super) rtl: bool,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) reduce_motion: bool,
    pub(super) animating: bool,
    pub(super) title_width: Pixels,
    pub(super) title_size: f32,
    pub(super) title_available: f32,
}

impl Render for NowPlaying {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.observe_visibility(window, cx);
        backdrop::sync(window, cx);
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let (shuffle, repeat) = {
            let queue = self.ui.engine.slices().queue.borrow();
            (queue.shuffle, queue.repeat)
        };
        let now = self.ui.engine.mono_ms();
        let position = self.playhead.at(slice.as_ref(), now);
        self.sync_seek(slice.as_ref(), position, window, cx);
        self.sync_volume(slice.as_ref(), window, cx);
        self.schedule_tick(slice.as_ref(), position, now, window, cx);
        let track_id = slice.track.as_ref().map(|track| track.id);
        self.sync_bookmarks(track_id, cx);

        let size = window.viewport_size();
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        let phone = width < 720.0;
        let panel = self.config.panel;
        let split = panel != Panel::None;
        let show_waveform = slice.duration_ms > 0
            && self.config.seek_look == SeekStyle::Waveform
            && (self.trimming.is_some() || !self.config.hidden.contains(&Hidden::Seek))
            && !(phone && split);
        self.sync_waveform(track_id.filter(|_| show_waveform), cx);
        let Some(track) = slice.track.clone() else {
            return empty_page(&self.ui, &tokens, self.config.background);
        };

        let slot = self.slot(panel, window, cx);
        let title_size = title_px(split, phone, width);
        let controls_w = controls_width_px(split, phone, width);
        // Reserve room for the Like button and its gap next to the title.
        let title_available = (controls_w - 52.0).max(80.0);
        let title_width = measure_title(window, &track.title, title_size);
        let line = nerds::line(&nerds::Facts::of(&slice, &track, position));
        let reduce_motion = cx.reduce_motion();
        let animating = slice.status == PlayStatus::Playing;
        let playing = matches!(slice.status, PlayStatus::Playing | PlayStatus::Buffering);
        let play_size = if phone || split { 64.0 } else { 68.0 };
        let play_radius = play_radius(playing, play_size, window, cx);
        let (slide, alpha) = song_reveal(slice.play, window, cx);
        let page = Page {
            tokens,
            ui: self.ui.clone(),
            seek: self.seek.clone(),
            volume: self.volume.clone(),
            weak: cx.weak_entity(),
            track,
            slice,
            shuffle,
            repeat,
            position,
            trimming: self.trimming,
            bookmarks: self.bookmarks.clone(),
            waveform: self.waveform.clone(),
            config: self.config.clone(),
            slot,
            split,
            slide,
            alpha,
            play_radius,
            line,
            phone,
            rtl: LayoutDirection::global(cx).is_rtl(),
            width,
            height,
            reduce_motion,
            animating,
            title_width,
            title_size,
            title_available,
        };
        page.render()
    }
}

impl Page {
    pub(super) fn render(&self) -> AnyElement {
        let mut root = div()
            .id("now-playing-page")
            .test_support()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(self.tokens.background)
            .text_color(self.tokens.ink);

        if self.config.background == BackgroundMode::Blurred {
            root = root.child(veil());
        }

        let content = if self.phone {
            if self.split {
                div()
                    .relative()
                    .size_full()
                    .p(px(16.0))
                    .child(self.side_panel())
                    .into_any_element()
            } else {
                self.phone_stage()
            }
        } else if self.split {
            div()
                .relative()
                .size_full()
                .flex()
                .items_stretch()
                .gap(px(28.0))
                .px(px(32.0))
                .py(px(24.0))
                .child(self.split_left())
                .child(div().flex_1().min_w_0().min_h_0().child(self.side_panel()))
                .into_any_element()
        } else {
            self.desktop_stage()
        };

        root.child(content).into_any_element()
    }

    pub(super) fn shows(&self, part: Hidden) -> bool {
        !self.config.hidden.contains(&part)
    }

    pub(super) fn shows_quality(&self) -> bool {
        self.config.show_quality && self.shows(Hidden::Nerds) && !self.line.is_empty()
    }

    fn cover_size(&self) -> f32 {
        cover_px(self.split, self.config.cover_small, self.phone, self.width, self.height)
    }

    fn cover_element(&self, size: f32) -> AnyElement {
        div()
            .id("now-playing-cover")
            .test_support()
            .relative()
            .left(px(20.0 * self.slide))
            .flex_shrink_0()
            .rounded(px(12.0))
            .overflow_hidden()
            .border_1()
            .border_color(self.tokens.sheet_edge)
            .child(cover(self.track.cover, px(size)))
            .into_any_element()
    }

    fn controls_column(&self, gap: f32) -> AnyElement {
        let mut column = div().w_full().min_w_0().flex().flex_col().gap(px(gap));
        if let Some(header) = self.header_row() {
            column = column.child(header);
        }
        if self.trimming.is_some() || self.shows(Hidden::Seek) {
            column = column.child(self.seek_block());
        }
        if self.shows(Hidden::Transport) {
            column = column.child(self.transport());
        }
        column = column.child(self.footer_row());
        column.into_any_element()
    }

    fn desktop_stage(&self) -> AnyElement {
        let mut row = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(52.0))
            .px(px(36.0))
            .py(px(28.0));
        if self.shows(Hidden::Cover) {
            row = row.child(self.cover_element(self.cover_size()));
        }
        let controls_w = controls_width_px(false, false, self.width);
        row.child(div().w(px(controls_w)).min_w_0().child(self.controls_column(22.0)))
            .into_any_element()
    }

    fn split_left(&self) -> AnyElement {
        let mut col = div()
            .w(px(controls_width_px(true, false, self.width).max(300.0)))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(20.0));
        if self.shows(Hidden::Cover) {
            col = col.child(self.cover_element(self.cover_size()));
        }
        col.child(self.controls_column(16.0)).into_any_element()
    }

    fn phone_stage(&self) -> AnyElement {
        let mut col = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(20.0))
            .px(px(20.0))
            .py(px(16.0));
        if self.shows(Hidden::Cover) {
            col = col.child(self.cover_element(self.cover_size()));
        }
        col.child(self.controls_column(16.0)).into_any_element()
    }

    fn side_panel(&self) -> AnyElement {
        let panel = self.config.panel;
        let weak_close = self.weak.clone();
        let close = icon_button(
            "now-playing-panel-close",
            IconName::Close,
            t!("now_playing.close-panel"),
        )
        .sized(px(32.0), px(16.0))
        .rounded(px(999.0))
        .text_color(self.tokens.ink_muted)
        .on_click(move |_, _, cx| {
            let _ = weak_close.update(cx, |view, cx| view.set_panel(Panel::None, cx));
        });

        let header = div()
            .w_full()
            .h(px(54.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(22.0))
            .pr(px(14.0))
            .border_b_1()
            .border_color(self.tokens.sheet_edge)
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(self.tokens.ink)
                    .child(text!(t!(panel.title_key()))),
            )
            .child(close);

        let body: AnyElement = match &self.slot {
            Some(view) => div()
                .size_full()
                .min_h_0()
                .min_w_0()
                .child(view.clone())
                .into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.0))
                .text_size(px(14.0))
                .text_color(self.tokens.ink_muted)
                .child(text!(t!("now_playing.panel-missing")))
                .into_any_element(),
        };

        div()
            .id(panel.id())
            .test_support()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(24.0))
            .overflow_hidden()
            .border_1()
            .border_color(self.tokens.sheet_edge)
            .child(frosted(FrostLevel::Strong).rounded(px(24.0)))
            .child(header)
            .child(div().flex_1().min_h_0().min_w_0().overflow_hidden().child(body))
            .into_any_element()
    }
}

fn empty_page(ui: &UiCx, tokens: &Tokens, background: BackgroundMode) -> AnyElement {
    let nav = ui.nav.clone();
    let library = button("now-playing-library", t!("now_playing.open-library"))
        .primary()
        .rounded(px(999.0))
        .icon(IconName::MusicLibrary2)
        .on_click(move |_, _, cx| {
            nav.go(
                Route {
                    kind: RouteKind::Tracks,
                    id: None,
                    text: None,
                },
                cx,
            );
        });

    let card = div()
        .relative()
        .w_full()
        .max_w(px(440.0))
        .p(px(32.0))
        .rounded(px(24.0))
        .overflow_hidden()
        .border_1()
        .border_color(tokens.sheet_edge)
        .child(frosted(FrostLevel::Strong).rounded(px(24.0)))
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .size(px(56.0))
                        .rounded(px(18.0))
                        .bg(tokens.accent_soft)
                        .text_color(tokens.accent_soft_ink)
                        .flex()
                        .items_center()
                        .justify_center()
                        .mb(px(4.0))
                        .child(gpui_kit::component::Icon::new(IconName::MusicNote).with_size(px(26.0))),
                )
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.ink)
                        .child(text!(t!("now_playing.empty-title"))),
                )
                .child(
                    div()
                        .max_w(px(300.0))
                        .text_center()
                        .text_size(px(14.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(t!("now_playing.empty-help"))),
                )
                .child(div().pt(px(6.0)).child(library)),
        );

    let mut root = div()
        .id("now-playing-empty")
        .test_support()
        .relative()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(28.0))
        .bg(tokens.background)
        .text_color(tokens.ink);
    if background == BackgroundMode::Blurred {
        root = root.child(veil());
    }
    root.child(card).into_any_element()
}
