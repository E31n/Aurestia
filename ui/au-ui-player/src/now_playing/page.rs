//! The calm Now Playing page: cover and simple controls, with Lyrics or Queue opening in a frosted panel beside it.

use std::sync::Arc;

use au_contracts::engine::{Bookmark, PlayStatus, PlaybackSlice, RepeatMode, ShuffleMode};
use au_contracts::model::Track;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::backdrop::{self, FrostLevel, frosted, veil};
use au_ui_kit::controls::{ButtonVariants, IconSized as _, Sizable as _, SliderState, button, icon_button};
use au_ui_kit::cover::cover;
use au_ui_kit::motion::{Category, Preset};
use au_ui_kit::{IconName, Tokens, UiCx, t};
use gpui_kit::base::LayoutDirection;
use gpui_kit::{
    AnyElement, AnyView, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Render, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity, Window, canvas, div, px,
    relative, text,
};

use super::layout::{BackgroundMode, Config, Hidden, Panel, SeekStyle};
use super::metrics::{
    controls_width_px, cover_px, fit_title, measure_title, play_radius, stage_gap, stage_pad, title_px,
};
use super::{NowPlaying, PANEL_RADIUS};

/// Everything one frame of the page is built from.
pub(super) struct Page<'a> {
    pub(super) tokens: Tokens,
    pub(super) ui: UiCx,
    pub(super) seek: Entity<SliderState>,
    pub(super) volume: Entity<SliderState>,
    pub(super) weak: WeakEntity<NowPlaying>,
    pub(super) track: &'a Track,
    pub(super) slice: &'a PlaybackSlice,
    pub(super) shuffle: ShuffleMode,
    pub(super) repeat: RepeatMode,
    pub(super) position: u32,
    pub(super) trimming: Option<super::trim::Trimming>,
    pub(super) bookmarks: &'a [Bookmark],
    pub(super) waveform: Option<Arc<[u8]>>,
    pub(super) config: &'a Config,
    pub(super) slot: Option<AnyView>,
    pub(super) split: bool,
    pub(super) audio_open: bool,
    pub(super) audio_details: bool,
    pub(super) inset_cover: bool,
    panel_left: f32,
    pub(super) slide: f32,
    pub(super) alpha: f32,
    pub(super) play_radius: f32,
    pub(super) phone: bool,
    pub(super) rtl: bool,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) static_loading: bool,
    pub(super) scroll_title: bool,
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
        let viewport = window.viewport_size();
        let size = self.area.unwrap_or(viewport);
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        let panel = self.config.panel;
        let split = panel != Panel::None;
        // The compact layout already stacks the cover above controls. Preserve the side
        // panel on wide screens when a listener explicitly asks for lyrics or the queue.
        let phone = (!split && self.config.stacked)
            || f32::from(viewport.width) < 720.0
            || width < if split { 648.0 } else { 500.0 };
        let stage = !(phone && split) && slice.track.is_some();
        if !stage {
            self.audio_open = false;
        }
        let show_seek =
            stage && (self.audio_open || self.trimming.is_some() || !self.config.hidden.contains(&Hidden::Seek));
        let show_quality = stage && self.config.show_quality && !self.config.hidden.contains(&Hidden::Nerds);
        let seekable = show_seek && slice.duration_ms > 0 && slice.status != PlayStatus::Loading;
        self.cancel_stale_drag(&slice, seekable, cx);
        let position = self.playhead.at(&slice, now);
        if seekable {
            self.sync_seek(&slice, position, window, cx);
        }
        self.sync_volume(&slice, window, cx);
        self.schedule_tick(&slice, position, now, show_seek || show_quality, window, cx);
        let track_id = slice.track.as_ref().map(|track| track.id).filter(|_| seekable);
        self.sync_bookmarks(track_id, cx);
        self.sync_waveform(
            (seekable && (self.audio_open || self.config.seek_look == SeekStyle::Waveform)).then_some(&slice),
            cx,
        );
        let Some(track) = slice.track.as_ref() else {
            self.slots.close_visualizer(window, cx);
            return empty_page(&self.ui, &tokens, self.config.background);
        };

        let slot = self.slot(panel, window, cx);
        let title_size = title_px(split, phone, width);
        let controls_w = controls_width_px(split, phone, width);
        // Reserve room for the Like button and its gap next to the title.
        let inset_cover =
            self.audio_open && (phone || split) && height < 630. && !self.config.hidden.contains(&Hidden::Cover);
        let title_available = (controls_w - if inset_cover { 122. } else { 54. }).max(80.0);
        let title_width = if self.config.hidden.contains(&Hidden::Title) || (phone && split) {
            0.0
        } else {
            f32::from(measure_title(window, &track.title, title_size))
        };
        let (title_size, title_width) = fit_title(title_size, title_width, title_available);
        let reduce_motion = !Category::Player.enabled(cx) || !window.is_visible();
        let animating = slice.status == PlayStatus::Playing && window.visibility().is_visible();
        let playing = matches!(slice.status, PlayStatus::Playing | PlayStatus::Buffering);
        let play_size = if phone || split { 64.0 } else { 68.0 };
        let play_radius = play_radius(playing, play_size, window, cx);
        // A replay keeps the same cover. Several skips can land in one frame.
        if self.shown_track.replace(track.id) != Some(track.id) {
            self.song.advance();
        }
        let slide = self
            .song
            .remaining("now-playing-song", Preset::Smooth, stage && !reduce_motion, window, cx);
        if panel != self.shown_panel {
            self.shown_panel = panel;
            self.panel_reveal.advance();
        }
        let panel_left =
            self.panel_reveal
                .remaining("now-playing-panel", Preset::Snappy, split && !reduce_motion, window, cx);
        let page = Page {
            tokens,
            ui: self.ui.clone(),
            seek: self.seek.clone(),
            volume: self.volume.clone(),
            weak: cx.weak_entity(),
            track,
            slice: &slice,
            shuffle,
            repeat,
            position,
            trimming: self.trimming,
            bookmarks: &self.bookmarks,
            waveform: self.waveform.samples(),
            config: &self.config,
            slot,
            split,
            audio_open: self.audio_open,
            audio_details: self.audio_details,
            inset_cover,
            panel_left,
            slide,
            alpha: 1.0 - 0.55 * slide * slide,
            play_radius,
            phone,
            rtl: LayoutDirection::global(cx).is_rtl(),
            width,
            height,
            static_loading: !Category::Loading.enabled(cx) || !window.is_visible(),
            scroll_title: animating && Category::Titles.enabled(cx),
            animating,
            title_width: px(title_width),
            title_size,
            title_available,
        };
        page.render()
    }
}

impl Page<'_> {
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
                self.stage()
            }
        } else if self.split {
            div()
                .relative()
                .size_full()
                .flex()
                .items_stretch()
                .gap(px(20.0))
                .px(px(stage_pad(self.width)))
                .py(px(16.0))
                .child(self.stage())
                .child(div().flex_1().min_w_0().min_h_0().child(self.side_panel()))
                .into_any_element()
        } else {
            self.stage()
        };

        // The page shares its window with a resizable rail and the title bar.
        let weak = self.weak.clone();
        let size = gpui_kit::Size {
            width: px(self.width),
            height: px(self.height),
        };
        let measure = canvas(
            move |bounds, window, cx| {
                if bounds.size != size {
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            view.area = Some(bounds.size);
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();
        root.child(content).child(measure).into_any_element()
    }

    pub(super) fn shows(&self, part: Hidden) -> bool {
        !self.config.hidden.contains(&part)
    }

    fn cover_size(&self) -> f32 {
        cover_px(self.split, self.config.cover_small, self.phone, self.width, self.height)
    }

    // Reserve room for transport and the footer even when the signal path is expanded.
    fn stage_cover_size(&self) -> f32 {
        if self.audio_open && (self.split || self.phone) {
            self.cover_size().min((self.height - 495.).max(96.))
        } else {
            self.cover_size()
        }
    }

    pub(super) fn cover_element(&self, size: f32) -> AnyElement {
        div()
            .id("now-playing-cover")
            .test_support()
            .relative()
            .left(px(20.0 * self.slide))
            .flex_shrink_0()
            .rounded(px(12.0))
            .overflow_hidden()
            .child(cover(self.track.cover, px(size)))
            .into_any_element()
    }

    fn controls_column(&self, gap: f32) -> AnyElement {
        let mut column = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(if self.audio_open {
                if self.height < 480. { 5. } else { 10. }
            } else {
                gap
            }))
            .child(self.header_row());
        if self.audio_open {
            let weak = self.weak.clone();
            let close = icon_button("audio-info-close", IconName::Close, t!("now_playing.close-panel"))
                .sized(px(34.), px(17.))
                .rounded_full()
                .text_color(self.tokens.ink_muted)
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |view, cx| view.toggle_audio(cx));
                });
            let player = self.weak.clone();
            let label = if self.audio_details {
                t!("audio_info.overview")
            } else {
                t!("audio_info.details")
            };
            let switch = button("audio-info-toggle", label)
                .ghost()
                .small()
                .rounded(px(16.))
                .text_color(self.tokens.accent)
                .bg(self.tokens.accent.opacity(0.10))
                .on_click(move |_, _, cx| {
                    let _ = player.update(cx, |view, cx| {
                        view.audio_details = !view.audio_details;
                        cx.notify();
                    });
                });
            let mut available = self.height - if self.split { 32. } else { 0. };
            if (self.phone || self.split) && self.shows(Hidden::Cover) && !self.inset_cover {
                available -= self.stage_cover_size() + 20.;
            }
            column = column.child(crate::nerds::strip(
                &self.ui,
                self.slice,
                self.track,
                &self.tokens,
                (controls_width_px(self.split, self.phone, self.width), available),
                crate::nerds::StudioControls {
                    close: close.into_any_element(),
                    expanded: self.audio_details,
                    switch: switch.into_any_element(),
                    seek: self.seek_block(),
                },
            ));
        } else if self.slice.download_percent.is_some() || self.trimming.is_some() || self.shows(Hidden::Seek) {
            column = column.child(self.seek_block());
        }
        if self.shows(Hidden::Transport) {
            column = column.child(self.transport());
        }
        column = column.child(self.footer_row());
        column.into_any_element()
    }

    fn stage(&self) -> AnyElement {
        let stacked = self.split || self.phone;
        let controls = controls_width_px(self.split, self.phone, self.width);
        let mut stage = div()
            .id("now-playing-stage")
            .relative()
            .h_full()
            .min_h_0()
            .overflow_y_scroll();
        stage = if self.split {
            stage.w(px(controls)).flex_shrink_0()
        } else {
            stage.w_full()
        };
        let mut content = div()
            .w_full()
            .min_h(relative(1.0))
            .flex()
            .items_center()
            .justify_center()
            .py(px(12.0));
        content = if stacked {
            content.flex_col().gap(px(20.0))
        } else {
            content.gap(px(stage_gap(self.width))).px(px(stage_pad(self.width)))
        };
        if self.shows(Hidden::Cover) && !self.inset_cover {
            content = content.child(self.cover_element(self.stage_cover_size()));
        }
        stage
            .child(
                content.child(
                    div()
                        .w(px(controls))
                        .min_w_0()
                        .flex_shrink_0()
                        .child(self.controls_column(if stacked { 12.0 } else { 16.0 })),
                ),
            )
            .into_any_element()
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

        // Embedded views own their heading and actions. Both reserve the final 48 px for Close.
        let compact = panel == Panel::Lyrics && {
            let lyrics = self.ui.engine.slices().lyrics.borrow();
            lyrics.track == Some(self.track.id) && lyrics.state == au_contracts::lyrics::LyricsState::Instrumental
        };
        let body: AnyElement = match &self.slot {
            Some(view) if panel == Panel::Visualizer => {
                div().size_full().pt(px(52.)).child(view.clone()).into_any_element()
            }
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
                .flex_col()
                .gap(px(8.0))
                .child(text!(t!(panel.title_key())))
                .child(text!(t!("now_playing.panel-missing")))
                .into_any_element(),
        };

        let mut surface = div()
            .id(panel.id())
            .test_support()
            .relative()
            .left(px(if self.rtl { -10.0 } else { 10.0 }) * self.panel_left)
            .opacity(1.0 - 0.32 * self.panel_left)
            .size_full()
            .rounded(PANEL_RADIUS)
            .overflow_hidden()
            .child(frosted(FrostLevel::Strong).rounded(PANEL_RADIUS))
            .child(body)
            .child(div().absolute().top(px(12.0)).right(px(12.0)).child(close));
        if compact {
            surface = surface.max_w(px(480.0)).max_h(px(320.0));
        }
        div()
            .size_full()
            .flex()
            .justify_center()
            .items_center()
            .child(surface)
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
                        .bg(tokens.accent_soft_fill())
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
