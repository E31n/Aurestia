//! The pieces of the Now Playing page: title, artist links, seek bar, transport, stats and the layout bar.

use std::time::Duration;

use au_contracts::engine::{Intent, LibraryIntent, PlayTarget, PlaybackIntent, PlayStatus};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    ButtonVariants, DropdownMenu, Sizable, button, icon_button, icon_toggle, menu_item, segmented, slider,
};
use au_ui_kit::{IconName, t};
use gpui_kit::component::Size;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, TestSupportExt as _, Window, div, px, relative, text,
};

use super::layout::{Hidden, Layout};
use super::metrics::marquee_ease;
use super::page::Page;
use super::{format_time, tabular};

impl Page {
    pub(super) fn meta(&self, centered: bool) -> Option<AnyElement> {
        let title = self.shows(Hidden::Title);
        let artist = self.shows(Hidden::Artist);
        if !title && !artist {
            return None;
        }
        let mut meta = div()
            .w_full()
            .max_w(px(self.column_width()))
            .flex()
            .flex_col()
            .gap(px(8.0));
        meta = if centered { meta.items_center() } else { meta.items_start() };
        if title {
            meta = meta.child(self.title(centered));
        }
        if artist {
            meta = meta.child(self.artists(centered));
        }
        Some(meta.into_any_element())
    }

    pub(super) fn title(&self, centered: bool) -> AnyElement {
        let size = self.title_size;
        let available = self.title_available;
        let text: SharedString = self.track.title.clone().into();
        let overflows = f32::from(self.title_width) > available + 0.5;
        let base = div()
            .id("now-playing-title")
            .test_support()
            .w_full()
            .max_w(px(available))
            .flex_shrink_0()
            .opacity(self.alpha)
            .text_size(px(size))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(relative(1.2));
        if !overflows {
            let mut line = div().w_full().child(text!(text));
            if centered {
                line = line.text_center();
            }
            return base.child(line).into_any_element();
        }
        if self.reduce_motion || !self.animating {
            let mut line = div().w_full().truncate().child(text!(text));
            if centered {
                line = line.text_center();
            }
            return base.child(line).into_any_element();
        }
        let overflow = (f32::from(self.title_width) - available).max(1.0);
        let moving = div()
            .relative()
            .whitespace_nowrap()
            .child(text!(text))
            .with_animation(
                "now-playing-title-text",
                Animation::new(Duration::from_secs(7))
                    .repeat()
                    .with_easing(marquee_ease),
                move |this, phase| this.left(px(-overflow * phase)),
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

    pub(super) fn artists(&self, centered: bool) -> AnyElement {
        let mut row = div()
            .w_full()
            .max_w(px(self.column_width()))
            .opacity(self.alpha)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0));
        row = if centered { row.justify_center() } else { row.justify_start() };
        for (index, artist) in self.track.artists.iter().enumerate() {
            if index > 0 {
                row = row.child(
                    div()
                        .id(("now-playing-artist-separator", index))
                        .text_size(px(16.0))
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
            let link = button(("now-playing-artist", index), artist.name.clone())
                .link()
                .with_size(Size::Large)
                .text_color(self.tokens.accent)
                .on_click(move |_, _, cx| {
                    nav.go(target.clone(), cx);
                });
            row = row.child(link);
        }
        row.into_any_element()
    }

    pub(super) fn seek_row(&self) -> AnyElement {
        let width = self.seek_width();
        let duration = self.slice.duration_ms;
        let buffered: Vec<(f32, f32)> = if duration == 0 {
            Vec::new()
        } else {
            let total = duration as f32;
            self.slice
                .buffered
                .iter()
                .map(|span| {
                    (
                        (span.start_ms as f32 / total).clamp(0.0, 1.0),
                        (span.end_ms as f32 / total).clamp(0.0, 1.0),
                    )
                })
                .filter(|(from, to)| from < to)
                .collect()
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
                        .top(px(4.0))
                        .bottom(px(4.0))
                        .left(relative(share))
                        .w(px(2.0))
                        .rounded(px(1.0))
                        .bg(self.tokens.accent),
                );
            }
        }
        div()
            .w_full()
            .max_w(px(width))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(48.0))
                    .flex()
                    .justify_end()
                    .font_features(tabular())
                    .text_size(px(12.0))
                    .text_color(self.tokens.ink_muted)
                    .child(text!(format_time(self.position))),
            )
            .child(
                div()
                    .id("now-playing-track")
                    .test_support()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .child(slider(&self.seek, t!("now_playing.seek")).buffered(buffered))
                    .child(marks),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(48.0))
                    .font_features(tabular())
                    .text_size(px(12.0))
                    .text_color(self.tokens.ink_muted)
                    .child(text!(format_time(duration))),
            )
            .into_any_element()
    }

    pub(super) fn transport(&self) -> AnyElement {
        let playing = matches!(self.slice.status, PlayStatus::Playing | PlayStatus::Buffering);
        let (play_icon, play_label) = if playing {
            (IconName::Pause, t!("now_playing.pause"))
        } else {
            (IconName::Play, t!("now_playing.play"))
        };

        let like_engine = self.ui.engine.clone();
        let like = icon_toggle(
            "now-playing-like",
            IconName::Heart,
            t!("now_playing.like"),
            self.track.state.liked,
        )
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
        });

        let previous_engine = self.ui.engine.clone();
        let previous = icon_button(
            "now-playing-previous",
            IconName::SkipPrevious,
            t!("now_playing.previous"),
        )
        .with_size(px(44.0))
        .on_click(move |_, _, _| previous_engine.dispatch(Intent::Playback(PlaybackIntent::Previous)));

        let play_engine = self.ui.engine.clone();
        let play = icon_button("now-playing-play", play_icon, play_label)
            .primary()
            .with_size(px(56.0))
            .rounded(px(28.0))
            .on_click(move |_, _, _| play_engine.dispatch(Intent::Playback(PlaybackIntent::Toggle)));

        let next_engine = self.ui.engine.clone();
        let next = icon_button("now-playing-next", IconName::SkipNext, t!("now_playing.next"))
            .with_size(px(44.0))
            .on_click(move |_, _, _| next_engine.dispatch(Intent::Playback(PlaybackIntent::Next)));

        let weak = self.weak.clone();
        let bookmark = icon_button("now-playing-bookmark", IconName::Bookmark, t!("now_playing.bookmark"))
            .on_click(move |_, _, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.add_bookmark(cx);
                });
            });

        div()
            .w_full()
            .max_w(px(self.seek_width()))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(if self.phone { 12.0 } else { 16.0 }))
            .child(like)
            .child(previous)
            .child(play)
            .child(next)
            .child(bookmark)
            .into_any_element()
    }

    pub(super) fn nerd_line(&self, centered: bool) -> AnyElement {
        let mut line = div()
            .id("now-playing-nerds")
            .test_support()
            .w_full()
            .max_w(px(self.column_width()))
            .flex_shrink_0()
            .opacity(self.alpha)
            .text_size(px(if self.phone { 11.0 } else { 12.0 }))
            .text_color(self.tokens.ink_muted)
            .child(text!(self.line.clone()));
        if centered {
            line = line.text_center();
        }
        line.into_any_element()
    }

    pub(super) fn top_bar(&self) -> AnyElement {
        let choices: Vec<SharedString> = Layout::ALL.iter().map(|layout| t!(layout.label())).collect();
        let weak = self.weak.clone();
        let choose = move |index: usize, _: &mut Window, cx: &mut App| {
            if let Some(layout) = Layout::ALL.get(index) {
                let _ = weak.update(cx, |view, cx| view.set_layout(*layout, cx));
            }
        };
        let layout = segmented(
            "now-playing-layout",
            t!("now_playing.layout"),
            choices,
            self.config.layout.index(),
        )
        .on_choose(choose);
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(layout)
            .child(self.more_button())
            .into_any_element()
    }

    fn more_button(&self) -> AnyElement {
        let weak = self.weak.clone();
        let hidden = self.config.hidden.clone();
        icon_button("now-playing-more", IconName::MenuDots, t!("now_playing.more"))
            .dropdown_menu(move |mut menu, _window, _cx| {
                for element in Hidden::ALL {
                    let showing = !hidden.contains(&element);
                    let label = if showing {
                        t!(element.hide_key())
                    } else {
                        t!(element.show_key())
                    };
                    let icon = if showing { IconName::Close } else { IconName::Check };
                    let weak = weak.clone();
                    let item = menu_item(label, icon, move |_, cx| {
                        let _ = weak.update(cx, |view, cx| view.toggle_hidden(element, cx));
                    });
                    menu = menu.item(item);
                }
                menu
            })
            .into_any_element()
    }
}
