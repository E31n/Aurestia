//! The calm pieces of the Now Playing page: title, artist, seek bar, five transport buttons and footer utilities.

use std::time::Duration;

use au_contracts::audio::Span;
use au_contracts::engine::{
    Intent, LibraryIntent, PlayStatus, PlayTarget, PlaybackIntent, QueueIntent, RepeatMode, ShuffleMode,
};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    ButtonVariants, DropdownMenu, IconSized as _, SeekLook, Sizable as _, icon_button, icon_toggle, menu_item,
    moving_icon, popup_menu, seek_bar, slider,
};
use au_ui_kit::loading::{loading_button, loading_line};
use au_ui_kit::{IconName, t};
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, TestSupportExt as _, div, px, relative, text,
};

use super::customise;
use super::layout::{Hidden, Panel, SeekStyle};
use super::metrics::marquee_ease;
use super::page::Page;
use super::{format_time, tabular};
use crate::nerds;

const SEEK_HEIGHT: f32 = 44.0;

impl Page<'_> {
    pub(super) fn header_row(&self) -> AnyElement {
        let title = self.shows(Hidden::Title);
        let artist = self.shows(Hidden::Artist);
        let loading = self.slice.download_percent.is_some()
            || matches!(self.slice.status, PlayStatus::Loading | PlayStatus::Buffering);

        let like_engine = self.ui.engine.clone();
        let like = div().id("now-playing-like-slot").test_support().flex_shrink_0().child(
            icon_toggle(
                "now-playing-like",
                IconName::Heart,
                t!("now_playing.like"),
                self.track.state.liked,
            )
            .with_size(px(38.0))
            .icon_size(px(20.0))
            .on_click(move |_, _, _| {
                let change = {
                    let slice = like_engine.slices().playback.borrow();
                    slice.track.as_ref().map(|track| (track.id, !track.state.liked))
                };
                if let Some((id, on)) = change {
                    like_engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
                        what: PlayTarget::Tracks(vec![id]),
                        on,
                    }));
                }
            }),
        );

        let mut meta = div().flex_1().min_w_0().flex().flex_col().items_start().gap(px(4.0));
        if title {
            meta = meta.child(self.title());
        }
        if artist {
            meta = meta.child(self.artists());
        }
        meta = meta.child(self.format_button());
        if loading {
            meta = meta.child(self.loading_line());
        }

        div()
            .w_full()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(16.0))
            .child(meta)
            .child(like)
            .into_any_element()
    }

    pub(super) fn title(&self) -> AnyElement {
        let size = self.title_size;
        let available = self.title_available;
        let text: SharedString = self.track.title.clone().into();
        let overflows = f32::from(self.title_width) > available * 2.0;
        let rtl = au_ui_kit::sung_line::is_rtl(&text);
        let base = div()
            .id("now-playing-title")
            .test_support()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .opacity(self.alpha)
            .text_size(px(size))
            .font_weight(FontWeight::BOLD)
            .line_height(relative(1.25))
            .text_color(self.tokens.ink);
        if !overflows || !self.scroll_title {
            let base = if rtl { base.text_right() } else { base };
            return base
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(text!(text)),
                )
                .into_any_element();
        }
        let overflow = (f32::from(self.title_width) - available).max(1.0);
        let moving = div()
            .relative()
            .w(self.title_width)
            .whitespace_nowrap()
            .child(text!(text))
            .with_animation(
                "now-playing-title-text",
                Animation::new(Duration::from_secs(7))
                    .repeat()
                    .with_easing(marquee_ease),
                move |this, phase| this.left(px(-overflow * if rtl { 1.0 - phase } else { phase })),
            );
        base.child(
            div()
                .id("now-playing-title-marquee")
                .test_support()
                .w_full()
                .overflow_hidden()
                .child(moving),
        )
        .into_any_element()
    }

    pub(super) fn artists(&self) -> AnyElement {
        let mut row = div()
            .w_full()
            .min_w_0()
            .opacity(self.alpha)
            .flex()
            .flex_wrap()
            .items_center();
        for (index, artist) in self.track.artists.iter().enumerate() {
            if index > 0 {
                row = row.child(
                    div()
                        .id(("now-playing-artist-separator", index))
                        .text_size(px(15.0))
                        .text_color(self.tokens.ink_muted)
                        .child(text!(t!("now_playing.artist-separator"))),
                );
            }
            let nav = self.ui.nav.clone();
            let target = Route {
                kind: RouteKind::Artist,
                id: Some(artist.id.0),
                text: None,
            };
            let name = div()
                .min_w_0()
                .truncate()
                .text_size(px(15.0))
                .text_color(self.tokens.ink_muted)
                .child(artist.name.clone());
            let link = Button::new(("now-playing-artist", index))
                .text()
                .max_w_full()
                .min_w_0()
                .accessibility_label(artist.name.clone())
                .child(name)
                .on_click(move |_, _, cx| {
                    nav.go(target.clone(), cx);
                });
            row = row.child(link);
        }
        row.into_any_element()
    }

    fn format_button(&self) -> AnyElement {
        let facts = nerds::Facts::of(self.slice, self.track, self.position);
        let advanced = self.config.show_quality && self.shows(Hidden::Nerds);
        let summary = if advanced {
            nerds::line(&facts)
        } else {
            nerds::compact(&facts)
        };
        let label = t!("now_playing.audio-info");
        let value = if summary.is_empty() {
            label.clone()
        } else {
            summary.into()
        };
        let caption = div()
            .min_w_0()
            .truncate()
            .text_size(px(12.0))
            .font_features(tabular())
            .child(text!(value.clone()));
        let player = self.weak.clone();
        let badge = Button::new("now-playing-audio-info")
            .text()
            .max_w_full()
            .h(px(24.0))
            .px(px(0.0))
            .text_color(if self.audio_open {
                self.tokens.accent
            } else {
                self.tokens.ink_muted
            })
            .accessibility_label(label)
            .tooltip(value)
            .child(if advanced {
                caption.id("now-playing-nerds").test_support().into_any_element()
            } else {
                caption.into_any_element()
            })
            .child(Icon::new(IconName::InfoCircle).with_size(px(14.0)));
        let mut popover = gpui_kit::component::popover::Popover::new("format-popover")
            .anchor(gpui_kit::Anchor::BottomLeft)
            .offset(px(7.))
            .trigger(badge)
            .open(self.audio_open)
            .on_open_change(move |open, _, cx| {
                let _ = player.update(cx, |view, cx| {
                    if view.audio_open != *open {
                        view.toggle_audio(cx);
                    }
                });
            })
            .p(px(0.))
            .rounded(px(14.));
        if self.audio_open {
            let weak = self.weak.clone();
            let close = icon_button("audio-info-close", IconName::Close, t!("now_playing.close-panel"))
                .sized(px(28.), px(15.))
                .rounded_full()
                .text_color(self.tokens.ink_muted)
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        if view.audio_open {
                            view.toggle_audio(cx)
                        }
                    });
                });
            let player = self.weak.clone();
            let label = if self.audio_details {
                t!("audio_info.overview")
            } else {
                t!("audio_info.details")
            };
            let switch = Button::new("audio-info-toggle")
                .label(label)
                .text()
                .small()
                .text_color(self.tokens.accent)
                .on_click(move |_, _, cx| {
                    let _ = player.update(cx, |view, cx| {
                        view.audio_details = !view.audio_details;
                        cx.notify();
                    });
                });
            popover = popover.child(nerds::audio_info(
                &self.ui,
                self.slice,
                self.track,
                &self.tokens,
                (self.width, self.height),
                nerds::InfoControls {
                    close: close.into_any_element(),
                    switch: switch.into_any_element(),
                    expanded: self.audio_details,
                },
            ));
        }
        popover.into_any_element()
    }

    fn loading_line(&self) -> AnyElement {
        div()
            .id("now-playing-loading")
            .test_support()
            .flex()
            .items_center()
            .gap(px(8.0))
            .pt(px(4.0))
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.tokens.ink_muted)
            .child(
                div()
                    .size(px(8.0))
                    .rounded(px(4.0))
                    .bg(self.tokens.accent_fill())
                    .flex_shrink_0(),
            )
            .child(text!(match self.slice.download_percent {
                Some(percent) => t!("now_playing.downloading", percent = u32::from(percent)),
                None => t!("now_playing.loading"),
            }))
            .into_any_element()
    }

    pub(super) fn seek_block(&self) -> AnyElement {
        let duration = self.slice.duration_ms;
        let span_shares = |span: &Span| {
            if duration == 0 {
                return None;
            }
            let start = span.start_ms.min(duration) as f32 / duration as f32;
            let end = span.end_ms.min(duration) as f32 / duration as f32;
            (start < end).then_some((start, end))
        };
        let mut marks = div().absolute().inset_0();
        if duration > 0 {
            for (index, mark) in self.bookmarks.iter().enumerate() {
                if mark.start_ms > duration {
                    continue;
                }
                let share = (mark.start_ms as f32 / duration as f32).clamp(0.0, 1.0);
                marks = marks.child(
                    div()
                        .id(("now-playing-bookmark", index))
                        .test_support()
                        .absolute()
                        .top_0()
                        .left(relative(if self.rtl { 1.0 - share } else { share }))
                        .ml(px(-2.0))
                        .size(px(4.0))
                        .rounded_full()
                        .bg(self.tokens.accent_fill()),
                );
            }
        }
        let loading = self.slice.status == PlayStatus::Loading;
        let track: AnyElement = if let Some(percent) = self.slice.download_percent {
            au_ui_kit::loading::download_line(
                "now-playing-download",
                t!("now_playing.downloading", percent = u32::from(percent)),
                percent,
                6.,
                &self.tokens,
            )
        } else if loading {
            loading_line(
                "now-playing-loading-rail",
                t!("now_playing.loading"),
                4.0,
                2.0,
                &self.tokens,
                self.static_loading,
            )
        } else if duration == 0 {
            // Until there is a scale there is no meaningful position for a thumb.
            div()
                .w_full()
                .h(px(4.0))
                .rounded_full()
                .bg(self.tokens.ink_subtle.opacity(0.35))
                .into_any_element()
        } else {
            let look = match self.config.seek_look {
                SeekStyle::Waveform => self.waveform.clone().map_or(SeekLook::Line, SeekLook::Waveform),
                SeekStyle::Wave => SeekLook::Wave,
                SeekStyle::Line => SeekLook::Line,
            };
            let bar = seek_bar(&self.seek, t!("now_playing.seek"))
                .look(look)
                .buffered(self.slice.buffered.iter().filter_map(span_shares))
                .span(self.slice.loop_range.as_ref().and_then(span_shares))
                .moving(self.animating);
            if self.trimming.is_some_and(|edit| edit.dragging) {
                bar.into_any_element()
            } else {
                bar.time(move |share| format_time((share * duration as f32).round() as u32).into())
                    .into_any_element()
            }
        };
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("now-playing-track")
                    .test_support()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .h(px(SEEK_HEIGHT))
                    .flex()
                    .items_center()
                    .child(track)
                    .child(marks)
                    .children(self.trim_marks())
                    .children(self.trim_playhead()),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .font_features(tabular())
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(self.tokens.ink_muted)
                    .child(text!(format_time(self.position)))
                    .child(text!(if duration == 0 {
                        // Not known before the song has begun.
                        "—".to_owned()
                    } else {
                        format_time(duration)
                    })),
            )
            .children(self.trim_row())
            .into_any_element()
    }

    pub(super) fn transport(&self) -> AnyElement {
        let playing = matches!(self.slice.status, PlayStatus::Playing | PlayStatus::Buffering);
        let (play_icon, play_label) = if playing {
            (IconName::Pause, t!("now_playing.pause"))
        } else {
            (IconName::Play, t!("now_playing.play"))
        };
        let play_size = if self.phone || self.split { 64.0 } else { 68.0 };

        let shuffle_on = self.shuffle != ShuffleMode::Off;
        let shuffle_engine = self.ui.engine.clone();
        let shuffle_next = if shuffle_on {
            ShuffleMode::Off
        } else {
            ShuffleMode::Tracks
        };
        let shuffle = icon_toggle(
            "now-playing-shuffle",
            IconName::Shuffle,
            t!("now_playing.shuffle"),
            shuffle_on,
        )
        .with_size(px(44.0))
        .icon_size(px(20.0))
        .on_click(move |_, _, _| {
            shuffle_engine.dispatch(Intent::Queue(QueueIntent::SetShuffle { mode: shuffle_next }));
        });

        let previous_engine = self.ui.engine.clone();
        let previous = icon_button(
            "now-playing-previous",
            IconName::SkipPrevious,
            t!("now_playing.previous"),
        )
        .text_color(self.tokens.ink)
        .on_click(move |_, _, _| previous_engine.dispatch(Intent::Playback(PlaybackIntent::Previous)));
        let previous = moving_icon("previous-motion", previous, px(44.0), px(24.0));

        let play_engine = self.ui.engine.clone();
        let play = if self.slice.status == PlayStatus::Loading {
            loading_button(
                "now-playing-play",
                t!("now_playing.loading"),
                play_size,
                self.play_radius,
                &self.tokens,
                self.static_loading,
            )
        } else {
            let button = icon_button("now-playing-play", play_icon, play_label)
                .primary()
                .rounded(px(self.play_radius))
                .text_color(self.tokens.accent_ink)
                .on_click(move |_, _, _| play_engine.dispatch(Intent::Playback(PlaybackIntent::Toggle)));
            moving_icon("play-motion", button, px(play_size), px(26.0)).into_any_element()
        };

        let next_engine = self.ui.engine.clone();
        let next = icon_button("now-playing-next", IconName::SkipNext, t!("now_playing.next"))
            .text_color(self.tokens.ink)
            .on_click(move |_, _, _| next_engine.dispatch(Intent::Playback(PlaybackIntent::Next)));
        let next = moving_icon("next-motion", next, px(44.0), px(24.0));

        let repeat_on = self.repeat != RepeatMode::Off;
        let repeat_icon = if self.repeat == RepeatMode::One {
            IconName::RepeatOne
        } else {
            IconName::Repeat
        };
        let repeat_next = match self.repeat {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            _ => RepeatMode::Off,
        };
        let repeat_engine = self.ui.engine.clone();
        let repeat = icon_toggle("now-playing-repeat", repeat_icon, t!("now_playing.repeat"), repeat_on)
            .with_size(px(44.0))
            .icon_size(px(20.0))
            .on_click(move |_, _, _| {
                repeat_engine.dispatch(Intent::Queue(QueueIntent::SetRepeat { mode: repeat_next }));
            });

        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(2.0))
            .child(div().id("now-playing-shuffle-slot").test_support().child(shuffle))
            .child(div().id("now-playing-previous-slot").test_support().child(previous))
            .child(div().id("now-playing-play-slot").test_support().child(play))
            .child(div().id("now-playing-next-slot").test_support().child(next))
            .child(div().id("now-playing-repeat-slot").test_support().child(repeat))
            .into_any_element()
    }

    pub(super) fn footer_row(&self) -> AnyElement {
        let muted = self.slice.dsp.muted || self.slice.dsp.volume <= 0.0;
        let volume_icon = if muted {
            IconName::VolumeCross
        } else if self.slice.dsp.volume < 0.45 {
            IconName::VolumeSmall
        } else {
            IconName::VolumeLoud
        };
        let mute_engine = self.ui.engine.clone();
        let next_muted = !muted;
        let mute = icon_button(
            "now-playing-mute",
            volume_icon,
            if next_muted {
                t!("now_playing.mute")
            } else {
                t!("now_playing.unmute")
            },
        )
        .text_color(if muted {
            self.tokens.accent
        } else {
            self.tokens.ink_muted
        })
        .on_click(move |_, _, _| {
            mute_engine.dispatch(Intent::Playback(PlaybackIntent::SetMuted { on: next_muted }));
        });

        let mute = moving_icon("mute-motion", mute, px(36.0), px(18.0));
        let volume_group = div()
            .flex()
            .flex_1()
            .min_w(px(106.0))
            .max_w(px(if self.phone { 140.0 } else { 170.0 }))
            .items_center()
            .gap(px(6.0))
            .child(mute)
            .child(
                div()
                    .id("now-playing-volume")
                    .test_support()
                    .flex_1()
                    .min_w(px(64.0))
                    .child(slider(&self.volume, t!("now_playing.volume")).dimmed(self.slice.dsp.muted)),
            );

        let lyrics_active = self.config.panel == Panel::Lyrics;
        let weak_lyrics = self.weak.clone();
        let mut lyrics_btn = icon_button(
            "now-playing-lyrics-toggle",
            IconName::ChatSquareQuote,
            t!("now_playing.lyrics"),
        )
        .sized(px(38.0), px(20.0))
        .rounded(px(999.0))
        .text_color(if lyrics_active {
            self.tokens.accent_soft_ink
        } else {
            self.tokens.ink_muted
        })
        .on_click(move |_, _, cx| {
            let _ = weak_lyrics.update(cx, |view, cx| view.toggle_panel(Panel::Lyrics, cx));
        });
        if lyrics_active {
            lyrics_btn = lyrics_btn.bg(self.tokens.accent_soft_fill());
        }

        let queue_active = self.config.panel == Panel::Queue;
        let weak_queue = self.weak.clone();
        let mut queue_btn = icon_button("now-playing-queue-toggle", IconName::Playlist, t!("now_playing.queue"))
            .sized(px(38.0), px(20.0))
            .rounded(px(999.0))
            .text_color(if queue_active {
                self.tokens.accent_soft_ink
            } else {
                self.tokens.ink_muted
            })
            .on_click(move |_, _, cx| {
                let _ = weak_queue.update(cx, |view, cx| view.toggle_panel(Panel::Queue, cx));
            });
        if queue_active {
            queue_btn = queue_btn.bg(self.tokens.accent_soft_fill());
        }

        let mut actions = div().flex().items_center().gap(px(4.0)).flex_shrink_0();
        if self.config.show_visualiser {
            let viz_nav = self.ui.nav.clone();
            actions = actions.child(
                icon_button(
                    "now-playing-visualiser",
                    IconName::Soundwave,
                    t!("now_playing.open-visualiser"),
                )
                .sized(px(38.0), px(20.0))
                .rounded(px(999.0))
                .text_color(self.tokens.ink_muted)
                .on_click(move |_, _, cx| {
                    viz_nav.go(
                        Route {
                            kind: RouteKind::Visualizer,
                            id: None,
                            text: None,
                        },
                        cx,
                    );
                }),
            );
        }
        actions = actions
            .child(div().id("now-playing-lyrics-slot").test_support().child(lyrics_btn))
            .child(div().id("now-playing-queue-slot").test_support().child(queue_btn))
            .child(self.more_button());

        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .flex_wrap()
            .child(volume_group)
            .child(actions)
            .into_any_element()
    }

    fn more_button(&self) -> AnyElement {
        let trim_menu = self.trim_menu();
        let weak_bookmark = self.weak.clone();
        let weak_customise = self.weak.clone();
        let audio_player = self.weak.clone();
        let album_id = self.track.album.as_ref().map(|album| album.id.0);
        let nav_album = self.ui.nav.clone();
        let nav_viz = self.ui.nav.clone();
        div()
            .id("now-playing-more-slot")
            .test_support()
            .child(
                icon_button("now-playing-more", IconName::MenuDots, t!("now_playing.more"))
                    .sized(px(38.0), px(20.0))
                    .rounded(px(999.0))
                    .text_color(self.tokens.ink_muted)
                    .dropdown_menu(move |menu, window, _cx| {
                        let mut menu = popup_menu(menu, window);
                        let weak_bookmark = weak_bookmark.clone();
                        menu = menu.item(menu_item(
                            t!("now_playing.bookmark"),
                            IconName::Bookmark,
                            move |_, cx| {
                                let _ = weak_bookmark.update(cx, |view, cx| {
                                    view.add_bookmark(cx);
                                });
                            },
                        ));
                        if let Some(id) = album_id {
                            let nav = nav_album.clone();
                            menu = menu.item(menu_item(
                                t!("now_playing.go-to-album"),
                                IconName::Vinyl,
                                move |_, cx| {
                                    nav.go(
                                        Route {
                                            kind: RouteKind::Album,
                                            id: Some(id),
                                            text: None,
                                        },
                                        cx,
                                    );
                                },
                            ));
                        }
                        let weak_panel = weak_customise.clone();
                        menu = menu.item(menu_item(
                            t!("now_playing.visualiser-panel"),
                            IconName::Soundwave,
                            move |_, cx| {
                                let _ = weak_panel.update(cx, |view, cx| view.toggle_panel(Panel::Visualizer, cx));
                            },
                        ));
                        let nav_viz = nav_viz.clone();
                        menu = menu
                            .item(menu_item(
                                t!("now_playing.open-visualiser"),
                                IconName::Soundwave,
                                move |_, cx| {
                                    nav_viz.go(
                                        Route {
                                            kind: RouteKind::Visualizer,
                                            id: None,
                                            text: None,
                                        },
                                        cx,
                                    );
                                },
                            ))
                            .separator();
                        let info = audio_player.clone();
                        menu = menu.item(menu_item(
                            t!("now_playing.audio-info"),
                            IconName::InfoCircle,
                            move |_, cx| {
                                let _ = info.update(cx, |view, cx| view.toggle_audio(cx));
                            },
                        ));
                        let weak_customise = weak_customise.clone();
                        menu = menu.item(menu_item(
                            t!("now_playing.customise"),
                            IconName::Tuning3,
                            move |window, cx| {
                                customise::open(weak_customise.clone(), window, cx);
                            },
                        ));
                        trim_menu(menu)
                    }),
            )
            .into_any_element()
    }
}
