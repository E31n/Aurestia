//! The bar at the bottom.

mod sleep;

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use au_contracts::engine::{Intent, LibraryIntent, PlayStatus, PlayTarget, PlaybackIntent, PlaybackSlice};
use au_contracts::nav::RouteKind;
use au_ui_kit::controls::{
    ButtonVariants, Disableable, DropdownMenu, IconSized as _, SliderEvent, SliderState, icon, icon_button,
    icon_toggle, menu_item, slider, slider_state,
};
use au_ui_kit::motion::{Preset, spring};
use au_ui_kit::{Command, IconName, Playhead, Registry, Tokens, UiCx, follow, t};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, FontFeatures, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement as _, Styled, Subscription, Task,
    TestSupportExt as _, Window, div, px, text,
};

use crate::nav;

/// Digits of one width, so that the time does not jiggle.
fn tabular() -> FontFeatures {
    static TABULAR: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
    TABULAR.clone()
}

/// Commands of the player that the palette and widgets can ask for.
pub fn register(reg: &mut Registry) {
    sleep::register(reg);
    reg.command(Command {
        id: "like-song",
        title: "shell.like-song",
        section: "player",
        keys: &["l"],
        widgets: Some("library"),
        run: |ui: &UiCx, _: &mut App| {
            let change = {
                let slice = ui.engine.slices().playback.borrow();
                slice.track.as_ref().map(|track| (track.id, !track.state.liked))
            };
            if let Some((id, on)) = change {
                ui.engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
                    what: PlayTarget::Tracks(vec![id]),
                    on,
                }));
            }
        },
    });
    reg.command(Command {
        id: "play-pause",
        title: "shell.play-pause",
        section: "player",
        keys: &["space"],
        widgets: Some("app"),
        run: |ui: &UiCx, _: &mut App| {
            ui.engine.dispatch(Intent::Playback(PlaybackIntent::Toggle));
        },
    });
    reg.command(Command {
        id: "next",
        title: "shell.next",
        section: "player",
        keys: &["j"],
        widgets: Some("app"),
        run: |ui: &UiCx, _: &mut App| {
            ui.engine.dispatch(Intent::Playback(PlaybackIntent::Next));
        },
    });
    reg.command(Command {
        id: "previous",
        title: "shell.previous",
        section: "player",
        keys: &["k"],
        widgets: Some("app"),
        run: |ui: &UiCx, _: &mut App| {
            ui.engine.dispatch(Intent::Playback(PlaybackIntent::Previous));
        },
    });
}

pub struct PlayerBar {
    ui: UiCx,
    seek: Entity<SliderState>,
    volume: Entity<SliderState>,
    playhead: Playhead,
    holding: bool,
    last_volume: f32,
    scheduled_for: Option<u64>,
    _tick: Option<Task<()>>,
    visibility: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
    cover_for: Option<Option<au_contracts::ids::CoverId>>,
    cover_path: Option<SharedString>,
    _cover_task: Option<Task<()>>,
}

impl PlayerBar {
    pub(crate) fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let slice = ui.engine.slices().playback.borrow().clone();
        let position = slice.position_at(ui.engine.mono_ms()).min(slice.duration_ms) as f32;
        let duration = slice.duration_ms.max(1) as f32;
        let volume = (slice.dsp.volume * 100.0).clamp(0.0, 100.0);
        let seek = slider_state(0.0, duration, position, cx);
        let volume_state = slider_state(0.0, 100.0, volume, cx);
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe(&seek, |bar: &mut Self, _, event: &SliderEvent, cx| {
            bar.seek_event(event, cx);
        }));
        subscriptions.push(
            cx.subscribe(&volume_state, |bar: &mut Self, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    let value = (value.end() / 100.0).clamp(0.0, 1.0);
                    bar.ui
                        .engine
                        .dispatch(Intent::Playback(PlaybackIntent::SetVolume { value }));
                    cx.notify();
                }
            }),
        );
        follow(&ui.engine.slices().playback, cx, |_: &mut Self, _, cx| cx.notify());
        Self {
            ui,
            seek,
            volume: volume_state,
            playhead: Playhead::default(),
            holding: false,
            last_volume: slice.dsp.volume,
            scheduled_for: None,
            _tick: None,
            visibility: None,
            _subscriptions: subscriptions,
            cover_for: None,
            cover_path: None,
            _cover_task: None,
        }
    }

    fn seek_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        let duration = self.ui.engine.slices().playback.borrow().duration_ms.max(1) as f32;
        match event {
            SliderEvent::Change(value) => {
                let ms = value.end().clamp(0.0, duration).round() as u32;
                self.holding = true;
                self.playhead.hold(ms);
                self.scheduled_for = None;
                self._tick = None;
            }
            SliderEvent::Release(value) => {
                let ms = value.end().clamp(0.0, duration).round() as u32;
                self.holding = false;
                self.playhead.let_go(ms, self.ui.engine.as_ref());
                self.scheduled_for = None;
            }
        }
        cx.notify();
    }

    fn sync_sliders(&mut self, slice: &PlaybackSlice, position: u32, window: &mut Window, cx: &mut Context<Self>) {
        let max = slice.duration_ms.max(1) as f32;
        if (self.seek.read(cx).max_value() - max).abs() > 0.5 {
            self.seek.update(cx, |state, cx| state.set_max(max, window, cx));
        }
        if !self.holding {
            let target = position.min(slice.duration_ms) as f32;
            if (self.seek.read(cx).value().end() - target).abs() >= 0.5 {
                self.seek.update(cx, |state, cx| state.set_value(target, window, cx));
            }
        }
        if (self.last_volume - slice.dsp.volume).abs() > f32::EPSILON {
            self.last_volume = slice.dsp.volume;
            let target = (slice.dsp.volume * 100.0).clamp(0.0, 100.0);
            if (self.volume.read(cx).value().end() - target).abs() >= 0.5 {
                self.volume.update(cx, |state, cx| state.set_value(target, window, cx));
            }
        }
    }

    /// A new frame only when the seconds of the shown time change: once a second while playing, never while
    /// paused, hidden or held.
    fn schedule_tick(
        &mut self,
        slice: &PlaybackSlice,
        position: u32,
        now: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let speed = f64::from(slice.dsp.speed);
        let at_end = slice.duration_ms > 0 && position >= slice.duration_ms && slice.loop_range.is_none();
        let ticking = slice.status == PlayStatus::Playing
            && !self.holding
            && speed > 0.0
            && window.visibility().is_visible()
            && !at_end;
        if !ticking {
            self.scheduled_for = None;
            self._tick = None;
            return;
        }
        let pos = f64::from(position);
        let next_second = (pos / 1000.0).floor() * 1000.0 + 1000.0;
        let wait_ms = ((next_second - pos).max(0.5) / speed).ceil().max(1.0) as u64;
        let due = now.saturating_add(wait_ms);
        if self.scheduled_for == Some(due) {
            return;
        }
        self.scheduled_for = Some(due);
        let task = cx.spawn(async move |bar, cx| {
            cx.background_executor().timer(Duration::from_millis(wait_ms)).await;
            let _ = bar.update(cx, |bar, cx| {
                bar.scheduled_for = None;
                cx.notify();
            });
        });
        self._tick = Some(task);
    }

    fn sync_cover(&mut self, cover: Option<au_contracts::ids::CoverId>, cx: &mut Context<Self>) {
        if self.cover_for == Some(cover) {
            return;
        }
        self.cover_for = Some(cover);
        self.cover_path = None;
        self._cover_task = None;
        let Some(id) = cover else {
            return;
        };
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |bar, cx| {
            let query = au_contracts::engine::Query::Cover { id, px: 96 };
            let answer = engine.query(query).await;
            let Ok(au_contracts::engine::QueryResult::Cover(cover)) = answer else {
                return;
            };
            let au_contracts::engine::CoverData::Path(path) = cover else {
                return;
            };
            let _ = bar.update(cx, |bar, cx| {
                if bar.cover_for == Some(Some(id)) {
                    bar.cover_path = Some(path.into());
                    cx.notify();
                }
            });
        });
        self._cover_task = Some(task);
    }
}

impl Render for PlayerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.visibility.is_none() {
            self.visibility = Some(cx.observe_window_visibility(window, |bar, visibility, _window, cx| {
                if !visibility.is_visible() {
                    bar.scheduled_for = None;
                    bar._tick = None;
                }
                cx.notify();
            }));
        }
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let now = self.ui.engine.mono_ms();
        let position = self.playhead.at(slice.as_ref(), now);
        self.sync_sliders(slice.as_ref(), position, window, cx);
        self.schedule_tick(slice.as_ref(), position, now, window, cx);
        self.sync_cover(slice.track.as_ref().and_then(|track| track.cover), cx);

        let width = f32::from(window.viewport_size().width);
        let phone = width < 720.0;
        let roomy = width >= 1100.0;

        let duration = slice.duration_ms;
        let buffered: Vec<(f32, f32)> = if duration == 0 {
            Vec::new()
        } else {
            let total = duration as f32;
            slice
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
        let title: SharedString = slice
            .track
            .as_ref()
            .map(|track| SharedString::from(track.title.clone()))
            .unwrap_or_else(|| t!("shell.nothing-playing"));
        let artist: SharedString = slice
            .track
            .as_ref()
            .map(|track| {
                SharedString::from(
                    track
                        .artists
                        .iter()
                        .map(|artist| artist.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            })
            .unwrap_or_default();
        let liked = slice.track.as_ref().is_some_and(|track| track.state.liked);
        let has_track = slice.track.is_some();
        let playing = slice.status == PlayStatus::Playing || slice.status == PlayStatus::Buffering;

        let cover_size = if phone { 40.0 } else { 48.0 };
        let cover_radius = if phone { 6.0 } else { 8.0 };
        let art_inner: AnyElement = match self.cover_path.as_ref() {
            Some(path) => div()
                .flex_shrink_0()
                .size(px(cover_size))
                .rounded(px(cover_radius))
                .overflow_hidden()
                .child(au_ui_kit::picture(path.clone()).size(px(cover_size)))
                .into_any_element(),
            None => cover_placeholder(&tokens, cover_size, cover_radius),
        };
        let open_player_ui = self.ui.clone();
        let art = div()
            .id("shell-open-player")
            .test_support()
            .flex_shrink_0()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(t!("shell.page-player"))
            .rounded(px(cover_radius))
            .on_click(move |_: &ClickEvent, _, cx| {
                open_player_ui.nav.go(nav::route(RouteKind::Player), cx);
            })
            .child(art_inner);

        let open_meta_ui = self.ui.clone();
        let mut meta = div()
            .id("shell-open-player-meta")
            .test_support()
            .flex()
            .flex_col()
            .min_w_0()
            .cursor_pointer()
            .on_click(move |_: &ClickEvent, _, cx| {
                open_meta_ui.nav.go(nav::route(RouteKind::Player), cx);
            });
        meta = if phone {
            meta.flex_1()
        } else {
            meta.flex_shrink_0().w(px(if roomy { 200.0 } else { 140.0 }))
        };
        meta = meta.child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(title)),
        );
        if !artist.is_empty() {
            meta = meta.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(tokens.ink_muted)
                    .child(text!(artist)),
            );
        }

        let like_engine = self.ui.engine.clone();
        let like_button = icon_toggle("shell-like", IconName::Heart, t!("shell.like"), liked);
        let like = slot(
            "shell-like-slot",
            like_button.on_click(move |_, _, _| {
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

        let previous_engine = self.ui.engine.clone();
        let previous = slot(
            "shell-previous-slot",
            icon_button("shell-previous", IconName::SkipPrevious, t!("shell.previous"))
                .disabled(!has_track)
                .on_click(move |_, _, _| {
                    previous_engine.dispatch(Intent::Playback(PlaybackIntent::Previous));
                }),
        );
        let play_radius = spring(
            "shell-play-radius",
            if playing { 12.0_f32 } else { 20.0_f32 },
            Preset::Smooth,
            window,
            cx,
        );
        let play_engine = self.ui.engine.clone();
        let (play_icon, play_label) = if playing {
            (IconName::Pause, t!("shell.pause"))
        } else {
            (IconName::Play, t!("shell.play"))
        };
        let play = slot(
            "shell-play-slot",
            icon_button("shell-play", play_icon, play_label)
                .primary()
                .sized(px(40.0), px(18.0))
                .rounded(px(play_radius))
                .text_color(tokens.accent_ink)
                .disabled(!has_track)
                .on_click(move |_, _, _| {
                    play_engine.dispatch(Intent::Playback(PlaybackIntent::Toggle));
                }),
        );
        let next_engine = self.ui.engine.clone();
        let next = slot(
            "shell-next-slot",
            icon_button("shell-next", IconName::SkipNext, t!("shell.next"))
                .disabled(!has_track)
                .on_click(move |_, _, _| {
                    next_engine.dispatch(Intent::Playback(PlaybackIntent::Next));
                }),
        );
        let transport = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(previous)
            .child(play)
            .child(next);

        let elapsed = div()
            .flex()
            .flex_shrink_0()
            .w(px(48.0))
            .justify_end()
            .font_features(tabular())
            .text_size(px(12.0))
            .text_color(tokens.ink_muted)
            .child(text!(format_time(position)));
        let total = div()
            .flex()
            .flex_shrink_0()
            .w(px(48.0))
            .font_features(tabular())
            .text_size(px(12.0))
            .text_color(tokens.ink_muted)
            .child(text!(format_time(duration)));
        let seek = div()
            .id("shell-seek-slot")
            .test_support()
            .flex()
            .flex_1()
            .min_w_0()
            .child(
                slider(&self.seek, t!("shell.seek"))
                    .buffered(buffered)
                    .disabled(!has_track),
            );
        let seek_group = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(elapsed)
            .child(seek)
            .child(total)
            .into_any_element();

        let volume = slot(
            "shell-volume-slot",
            div().w(px(96.0)).child(slider(&self.volume, t!("shell.volume"))),
        );

        let outputs = slice.outputs.clone();
        let current_output = slice.output.as_ref().map(|device| device.key.clone());
        let output_engine = self.ui.engine.clone();
        let sound_nav = self.ui.nav.clone();
        let ui = self.ui.clone();
        let output_button = icon_button("shell-output", IconName::Speaker, t!("shell.output"));
        let output = slot(
            "shell-output-slot",
            output_button.dropdown_menu(move |menu, _window, cx| {
                let engine = output_engine.clone();
                let item = menu_item(t!("shell.output-system"), IconName::Monitor, move |_, _| {
                    engine.dispatch(Intent::Playback(PlaybackIntent::SelectOutput { device: None }));
                });
                let mut menu = menu.item(item);
                for device in outputs.clone() {
                    let engine = output_engine.clone();
                    let key = device.key.clone();
                    let icon = if current_output.as_deref() == Some(device.key.as_str()) {
                        IconName::Check
                    } else {
                        IconName::Speaker
                    };
                    let item = menu_item(device.name, icon, move |_, _| {
                        engine.dispatch(Intent::Playback(PlaybackIntent::SelectOutput {
                            device: Some(key.clone()),
                        }));
                    });
                    menu = menu.item(item);
                }
                let nav = sound_nav.clone();
                let ambient_nav = sound_nav.clone();
                menu.separator()
                    .item(sleep::item(ui.clone(), cx))
                    .item(menu_item(
                        t!("shell.output-ambient"),
                        IconName::CloudRain,
                        move |_, cx| {
                            ambient_nav.go(nav::route(RouteKind::Ambient), cx);
                        },
                    ))
                    .item(menu_item(t!("shell.output-sound"), IconName::Settings, move |_, cx| {
                        nav.go(nav::route(RouteKind::Sound), cx);
                    }))
            }),
        );

        let queue_ui = self.ui.clone();
        let queue = slot(
            "shell-queue-slot",
            icon_button("shell-queue", IconName::Playlist, t!("shell.queue")).on_click(move |_, _, cx| {
                queue_ui.nav.go(nav::route(RouteKind::Queue), cx);
            }),
        );
        let lyrics_ui = self.ui.clone();
        let lyrics = slot(
            "shell-lyrics-slot",
            icon_button("shell-lyrics", IconName::ChatSquareQuote, t!("shell.lyrics")).on_click(move |_, _, cx| {
                lyrics_ui.nav.go(nav::route(RouteKind::Lyrics), cx);
            }),
        );

        let mut bar = div()
            .id("shell-player-bar")
            .test_support()
            .flex()
            .items_center()
            .w_full()
            .h(px(72.0))
            .flex_shrink_0()
            .bg(tokens.surface)
            .border_t_1()
            .border_color(tokens.border);
        if phone {
            let top = div()
                .flex()
                .items_center()
                .gap_2()
                .child(art)
                .child(meta)
                .child(like)
                .child(transport);
            bar = bar
                .flex_col()
                .items_stretch()
                .gap_1()
                .px_3()
                .py_1()
                .child(top)
                .child(seek_group);
        } else {
            let mut row = div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_3()
                .child(art)
                .child(meta)
                .child(like)
                .child(transport)
                .child(seek_group);
            if roomy {
                row = row.child(volume).child(output).child(queue).child(lyrics);
            } else {
                row = row.child(volume).child(queue);
            }
            bar = bar.px_4().child(row);
        }
        bar
    }
}

fn slot(id: &'static str, child: impl IntoElement) -> impl IntoElement {
    div().id(id).test_support().flex().child(child)
}

fn cover_placeholder(tokens: &Tokens, size: f32, radius: f32) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .size(px(size))
        .items_center()
        .justify_center()
        .rounded(px(radius))
        .bg(tokens.surface_raised)
        .border_1()
        .border_color(tokens.border)
        .child(icon("music-note").text_color(tokens.ink_muted))
        .into_any_element()
}

fn format_time(ms: u32) -> String {
    let total = u64::from(ms) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}
