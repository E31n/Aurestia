//! Keep both marks local until Save. Preview temporarily borrows the current transport.

use std::time::Duration;

use au_contracts::audio::Span;
use au_contracts::engine::{Intent, LibraryIntent, PlayStatus, PlaybackIntent};
use au_contracts::ids::TrackId;
use au_contracts::model::Trim;
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, Sizable as _, SliderEvent, SliderState, button, icon_button, slider,
};
use au_ui_kit::{IconName, Tokens, UiCx, follow, t};
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Task,
    Window, div, px, text,
};

use super::timestamp;

struct Preview {
    position: u32,
    playing: bool,
    range: Option<Span>,
    _timer: Task<()>,
}

struct Editor {
    ui: UiCx,
    track: TrackId,
    title: String,
    play: u64,
    duration: u32,
    start: u32,
    end: u32,
    bar: Entity<SliderState>,
    preview: Option<Preview>,
    _changes: Subscription,
}

pub fn open_trim(ui: UiCx, window: &mut Window, cx: &mut App) {
    let play = ui.engine.slices().playback.borrow().clone();
    let Some(track) = &play.track else { return };
    let duration = if play.duration_ms > 0 {
        play.duration_ms
    } else {
        track.duration_ms
    };
    if duration == 0 {
        return;
    }
    let end = track.trim.end_ms.unwrap_or(duration).clamp(1, duration);
    let start = track.trim.start_ms.min(end - 1);
    let bar = cx.new(|_| {
        SliderState::new()
            .min(0.0)
            .max(duration as f32)
            .step(10.0)
            .default_value((start as f32, end as f32))
    });
    let editor = cx.new(|cx: &mut Context<Editor>| {
        let changes = cx.subscribe(&bar, |view, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(value) = event {
                let start = value.start().round() as u32;
                let end = value.end().round() as u32;
                if start < end && end <= view.duration {
                    view.start = start;
                    view.end = end;
                }
                cx.notify();
            }
        });
        follow(&ui.engine.slices().playback, cx, |view, play, _| {
            if play.play != view.play {
                view.preview = None;
            }
        });
        Editor {
            ui,
            track: track.id,
            title: track.title.clone(),
            play: play.play,
            duration,
            start,
            end,
            bar,
            preview: None,
            _changes: changes,
        }
    });
    window.open_dialog(cx, move |dialog, window, _| {
        let content = editor.clone();
        let closing = editor.clone();
        dialog
            .title(t!("practice.trim"))
            .centered()
            .keyboard(true)
            .w((window.viewport_size().width - px(24.0)).min(px(480.0)))
            .content(move |body, _, _| body.child(content.clone()))
            .on_close(move |_, _, cx| closing.update(cx, |view, _| view.restore()))
    });
}

impl Editor {
    fn current(&self) -> bool {
        let play = self.ui.engine.slices().playback.borrow();
        play.play == self.play && play.track.as_ref().is_some_and(|track| track.id == self.track)
    }

    fn send(&self, intent: PlaybackIntent) {
        self.ui.engine.dispatch(Intent::Playback(intent));
    }

    fn seek(&self, ms: u32) {
        self.send(PlaybackIntent::SeekTo {
            ms,
            play: self.play,
            sequence: self.ui.engine.next_seek_sequence(),
        });
    }

    fn restore(&mut self) {
        if let Some(preview) = self.preview.take()
            && self.current()
        {
            if !preview.playing {
                self.send(PlaybackIntent::Pause);
            }
            self.send(PlaybackIntent::SetLoop { range: preview.range });
            self.seek(preview.position);
            if preview.playing {
                self.send(PlaybackIntent::Play);
            }
        }
    }

    fn listen(&mut self, mark: u32, cx: &mut Context<Self>) {
        if !self.current() {
            return;
        }
        let play = self.ui.engine.slices().playback.borrow().clone();
        let start_ms = mark.saturating_sub(1000).min(self.duration.saturating_sub(2000));
        let end_ms = start_ms.saturating_add(2000).min(self.duration);
        // Keep the last second of a song from advancing the queue before the timer fires.
        self.send(PlaybackIntent::SetLoop {
            range: Some(Span { start_ms, end_ms }),
        });
        self.seek(start_ms);
        self.send(PlaybackIntent::Play);
        let ms = (f64::from(end_ms - start_ms) / f64::from(play.dsp.speed).max(0.5)).round() as u64;
        let timer = cx.spawn(async move |editor, cx| {
            cx.background_executor().timer(Duration::from_millis(ms)).await;
            let _ = editor.update(cx, |editor, cx| {
                editor.restore();
                cx.notify();
            });
        });
        // A second click replaces the timer, preserving the original return position.
        if let Some(preview) = &mut self.preview {
            preview._timer = timer;
        } else {
            self.preview = Some(Preview {
                position: play.position_at(self.ui.engine.mono_ms()),
                playing: play.status == PlayStatus::Playing,
                range: play.loop_range,
                _timer: timer,
            });
        }
        cx.notify();
    }

    fn set_mark(&mut self, start: bool, ms: u32) {
        if start {
            self.start = ms.min(self.end - 1);
        } else {
            self.end = ms.clamp(self.start + 1, self.duration);
        }
    }

    fn mark_row(&self, start: bool, cx: &Context<Self>) -> impl IntoElement {
        let (ms, label, now, listen, earlier, later) = if start {
            (
                self.start,
                t!("practice.start", time = timestamp(self.start)),
                "trim-now-start",
                "trim-listen-start",
                t!("practice.start-earlier"),
                t!("practice.start-later"),
            )
        } else {
            (
                self.end,
                t!("practice.end", time = timestamp(self.end)),
                "trim-now-end",
                "trim-listen-end",
                t!("practice.end-earlier"),
                t!("practice.end-later"),
            )
        };
        let step = |delta| {
            cx.listener(move |view, _: &gpui_kit::ClickEvent, _, cx| {
                view.set_mark(start, ms.saturating_add_signed(delta));
                cx.notify();
            })
        };
        let set_name = if start {
            t!("practice.now-start")
        } else {
            t!("practice.now-end")
        };
        let listen_name = if start {
            t!("practice.listen-start")
        } else {
            t!("practice.listen-end")
        };
        let mark = h_flex()
            .flex_shrink_0()
            .child(icon_button(("trim-minus", usize::from(start)), IconName::Minus, earlier).on_click(step(-10)))
            .child(div().font_features(crate::now_playing::tabular()).child(text!(label)))
            .child(icon_button(("trim-plus", usize::from(start)), IconName::Add, later).on_click(step(10)));
        let actions = h_flex()
            .gap_1()
            .child(
                button(now, t!("practice.now"))
                    .accessibility_label(set_name)
                    .ghost()
                    .small()
                    .disabled(!self.current())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if view.current() {
                            let ms = view
                                .ui
                                .engine
                                .slices()
                                .playback
                                .borrow()
                                .position_at(view.ui.engine.mono_ms());
                            view.set_mark(start, ms);
                            cx.notify();
                        }
                    })),
            )
            .child(
                icon_button(listen, IconName::Play, listen_name)
                    .disabled(!self.current())
                    .on_click(cx.listener(move |view, _, _, cx| view.listen(ms, cx))),
            );
        h_flex()
            .w_full()
            .flex_wrap()
            .justify_between()
            .child(mark)
            .child(actions)
    }

    fn save(&mut self) {
        self.restore();
        self.ui.engine.dispatch(Intent::Library(LibraryIntent::SetTrim {
            track: self.track,
            trim: Trim {
                start_ms: self.start,
                end_ms: (self.end < self.duration).then_some(self.end),
            },
        }));
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.restore();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let value = self.bar.read(cx).value();
        let target = (self.start as f32, self.end as f32);
        if (value.start(), value.end()) != target {
            self.bar.update(cx, |state, cx| state.set_value(target, window, cx));
        }
        let label = t!(
            "practice.range",
            start = timestamp(self.start),
            end = timestamp(self.end)
        );
        let muted = Tokens::get(cx).ink_muted;
        let footer = h_flex()
            .w_full()
            .gap_2()
            .flex_wrap()
            .justify_between()
            .pt_2()
            .child(
                button("trim-remove", t!("practice.remove"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.start = 0;
                        view.end = view.duration;
                        cx.notify();
                    })),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("trim-cancel", t!("practice.cancel"))
                            .outline()
                            .small()
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.restore();
                                window.close_dialog(cx);
                            })),
                    )
                    .child(
                        button("trim-save", t!("practice.save"))
                            .primary()
                            .small()
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.save();
                                window.close_dialog(cx);
                            })),
                    ),
            );
        v_flex()
            .w_full()
            .gap_3()
            .text_size(px(14.0))
            .child(div().truncate().text_color(muted).child(self.title.clone()))
            .child(div().px_2().py_2().child(slider(&self.bar, label)))
            .child(self.mark_row(true, cx))
            .child(self.mark_row(false, cx))
            .child(footer)
    }
}
