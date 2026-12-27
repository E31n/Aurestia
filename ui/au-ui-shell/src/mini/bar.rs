use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use au_contracts::engine::{HomeIntent, Intent, PlayStatus, PlaybackIntent};
use au_contracts::home::Action;
use au_ui_kit::controls::{IconSized as _, icon_button};
use au_ui_kit::cover::cover;
use au_ui_kit::loading::loading_button;
use au_ui_kit::{IconName, Playhead, Tokens, UiCx, follow, t};
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point, Render,
    SharedString, Styled as _, Subscription, Task, Window, WindowControlArea, div, px, relative, text,
};

use super::{Style, place::ART_SIDE, remember};
use crate::player_bar::format_time;
use gpui_kit::{MouseDownEvent, black, linear_color_stop, linear_gradient, white};

pub struct Mini {
    ui: UiCx,
    tiny: bool,
    artwork: bool,
    playhead: Playhead,
    _bounds: Subscription,
    moved: Option<Point<Pixels>>,
    _save: Option<Task<()>>,
    tick: Option<Task<()>>,
}

impl Mini {
    pub fn new(ui: UiCx, tiny: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_style(ui, Style::bar(tiny), window, cx)
    }

    pub(super) fn with_style(ui: UiCx, style: Style, window: &mut Window, cx: &mut Context<Self>) -> Self {
        follow(&ui.engine.slices().playback, cx, |_, _, _| {});
        follow(&ui.engine.slices().theme, cx, |_, _, _| {});
        let bounds = cx.observe_window_bounds(window, |bar, window, cx| {
            let origin = window.bounds().origin;
            if bar.moved == Some(origin) {
                return;
            }
            bar.moved = Some(origin);
            bar._save = Some(cx.spawn(async move |bar, cx| {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let _ = bar.update(cx, |bar, _| bar.flush());
            }));
        });
        cx.on_release(|bar, _| bar.flush()).detach();
        Self {
            ui,
            tiny: style == Style::Tiny,
            artwork: style == Style::Artwork,
            playhead: Playhead::default(),
            _bounds: bounds,
            moved: None,
            _save: None,
            tick: None,
        }
    }

    fn flush(&mut self) {
        if let Some(origin) = self.moved.take() {
            remember(self.ui.engine.as_ref(), origin);
        }
    }

    fn open_on_double_click(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.click_count == 2 {
            window.prevent_default();
            cx.stop_propagation();
            self.ui.engine.dispatch(Intent::Home(HomeIntent::Act {
                action: Action::new("app.open"),
            }));
        } else if !cfg!(windows) {
            window.start_window_move();
        }
    }

    fn seek_strip(&self, rail: gpui_kit::Div, play: u64, cx: &mut Context<Self>) -> gpui_kit::Div {
        let bounds = Rc::new(Cell::new(None::<(Pixels, Pixels)>));
        let measured = bounds.clone();
        // The hit area is taller than the painted line. Use the measured width so
        // elapsed labels of different lengths never skew the seek position.
        div()
            .flex()
            .cursor_pointer()
            .on_children_prepainted(move |children, _, _| {
                measured.set(children.first().map(|b| (b.left(), b.size.width)));
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    let Some((left, width)) = bounds.get() else { return };
                    let song = view.ui.engine.slices().playback.borrow().clone();
                    if event.click_count != 1
                        || width <= px(0.)
                        || song.play != play
                        || song.duration_ms == 0
                        || matches!(song.status, PlayStatus::Loading | PlayStatus::Buffering)
                    {
                        return;
                    }
                    let ratio = (f32::from(event.position.x - left) / f32::from(width)).clamp(0., 1.);
                    view.playhead.let_go(
                        (ratio * song.duration_ms as f32).round() as u32,
                        view.ui.engine.as_ref(),
                    );
                    cx.notify();
                }),
            )
            .child(rail)
    }

    fn controls(&self, playing: bool, loading: Option<(Tokens, bool)>) -> impl IntoElement + use<> {
        let (play, label) = if playing {
            (IconName::Pause, t!("shell.pause"))
        } else {
            (IconName::Play, t!("shell.play"))
        };
        let commands = [
            (
                "mini-previous",
                IconName::SkipPrevious,
                t!("shell.previous"),
                PlaybackIntent::Previous,
            ),
            ("mini-play", play, label, PlaybackIntent::Toggle),
            ("mini-next", IconName::SkipNext, t!("shell.next"), PlaybackIntent::Next),
        ];
        let side = if self.tiny { 28.0 } else { 32.0 };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(commands.into_iter().map(move |(id, icon, label, intent)| {
                if let Some((tokens, still)) = loading
                    && id == "mini-play"
                {
                    return loading_button(id, t!("shell.loading-song"), side, side * 0.5, &tokens, still);
                }
                let engine = self.ui.engine.clone();
                let glyph = if id == "mini-play" { 20.0 } else { 16.0 };
                icon_button(id, icon, label)
                    .sized(px(side), px(glyph))
                    .on_click(move |_, _, _| {
                        engine.dispatch(Intent::Playback(intent.clone()));
                    })
                    .into_any_element()
            }))
    }
}

impl Render for Mini {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let song = self.ui.engine.slices().playback.borrow().clone();
        let playing = matches!(song.status, PlayStatus::Playing | PlayStatus::Buffering);
        let loading = (song.status == PlayStatus::Loading).then(|| {
            (
                tokens,
                !window.is_visible()
                    || !au_ui_kit::motion::Category::Loading.enabled(cx)
                    || self.ui.engine.slices().theme.borrow().reduce_motion,
            )
        });
        let track = song.track.as_ref();
        let title = track
            .map(|track| SharedString::from(track.title.clone()))
            .unwrap_or_else(|| t!("shell.nothing-playing"));
        let artist = track
            .map(|track| {
                track
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let position = self.playhead.at(&song, self.ui.engine.mono_ms());
        let progress = progress(position, song.duration_ms);
        if song.status != PlayStatus::Playing || !window.is_visible() {
            self.tick = None;
        } else if self.tick.is_none() {
            let delay = 1_000 - u64::from(position % 1_000);
            self.tick = Some(cx.spawn(async move |bar, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(delay.max(80)))
                    .await;
                let _ = bar.update(cx, |bar, cx| {
                    bar.tick = None;
                    cx.notify();
                });
            }));
        }
        if self.artwork {
            let shade = white().opacity(0.78);
            let accent = gpui_kit::rgb(0x70ded1);
            let timeline = div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .flex()
                .items_center()
                .gap_2()
                .w_full()
                .mt_2()
                .text_size(px(13.0))
                .text_color(shade)
                .child(text!(format_time(position)))
                .child(
                    self.seek_strip(
                        div()
                            .w_full()
                            .h(px(3.0))
                            .rounded_full()
                            .bg(white().opacity(0.25))
                            .child(div().h_full().rounded_full().w(relative(progress)).bg(accent)),
                        song.play,
                        cx,
                    )
                    .flex_1()
                    .items_center()
                    .h(px(20.)),
                )
                .child(text!(if song.duration_ms == 0 {
                    "--:--".to_owned()
                } else {
                    format_time(song.duration_ms)
                }));
            let controls = div()
                .occlude()
                .absolute()
                .top(px(10.))
                .right(px(10.))
                .rounded_full()
                .bg(tokens.surface.opacity(0.94))
                .invisible()
                .group_hover("mini-artwork", |style| style.visible())
                .child(self.controls(playing, loading));
            return div()
                .group("mini-artwork")
                .relative()
                .size_full()
                .overflow_hidden()
                .bg(tokens.surface)
                .child(cover(track.and_then(|track| track.cover), px(ART_SIDE)).round(px(0.)))
                .child(artwork_shade())
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .p(px(18.0))
                        .text_color(white())
                        .window_control_area(WindowControlArea::Drag)
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::open_on_double_click))
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(23.))
                                .font_weight(FontWeight::BOLD)
                                .child(text!(title)),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(17.))
                                .text_color(shade)
                                .child(text!(artist)),
                        )
                        .child(timeline),
                )
                .child(controls)
                .into_any_element();
        }
        let art = px(if self.tiny { 36.0 } else { 60.0 });
        let padding = px(if self.tiny { 8.0 } else { 12.0 });
        let drag = div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(padding)
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .flex_shrink_0()
                    .size(art)
                    .child(cover(track.and_then(|track| track.cover), art)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(if self.tiny { 12.0 } else { 14.0 }))
                            .child(text!(title)),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_color(tokens.ink_muted)
                            .text_size(px(if self.tiny { 11.0 } else { 12.0 }))
                            .child(text!(artist)),
                    ),
            );
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.sheet_edge)
            .text_color(tokens.ink)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .min_h_0()
                    .px(padding)
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::open_on_double_click))
                    .gap_1()
                    .child(drag)
                    .child(self.controls(playing, loading)),
            )
            .child(
                self.seek_strip(
                    div()
                        .w_full()
                        .h(px(2.0))
                        .bg(tokens.surface_raised)
                        .child(div().h_full().w(relative(progress)).bg(tokens.accent)),
                    song.play,
                    cx,
                )
                .w_full()
                .items_end()
                .h(px(8.))
                .flex_shrink_0(),
            )
            .into_any_element()
    }
}

pub(super) fn artwork_shade() -> impl IntoElement {
    div().absolute().inset_0().bg(linear_gradient(
        180.0,
        linear_color_stop(black().opacity(0.0), 0.28),
        linear_color_stop(black().opacity(0.92), 1.0),
    ))
}

fn progress(position: u32, duration: u32) -> f32 {
    if duration == 0 {
        return 0.0;
    }
    position.min(duration) as f32 / duration as f32
}

#[cfg(test)]
mod tests {
    use super::progress;

    #[test]
    fn unknown_length_does_not_look_finished() {
        assert_eq!(progress(42_000, 0), 0.0);
        assert_eq!(progress(42_000, 84_000), 0.5);
        assert_eq!(progress(42_000, 40_000), 1.0);
    }
}
