//! Temporary playback changes owned by one visit to the lyrics page.

mod trim;

pub use trim::open_trim;

use au_contracts::audio::Span;
use au_contracts::engine::{Intent, PlaybackIntent, PlaybackSlice};
use au_ui_kit::UiCx;

pub(crate) fn timestamp(ms: u32) -> String {
    format!("{}:{:02}.{:02}", ms / 60_000, ms / 1000 % 60, ms / 10 % 100)
}

#[derive(Clone, Copy)]
pub(crate) enum Control {
    Start,
    End,
    Speed,
    Pitch,
}

#[derive(Clone, Copy)]
struct Settings {
    range: Option<Span>,
    speed: f32,
    pitch: f32,
}

pub(crate) struct Session {
    ui: UiCx,
    pub play: u64,
    original: Settings,
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub speed: f32,
    pub pitch: f32,
    anchor: Option<(usize, Span)>,
    lines: Option<(usize, usize)>,
}

impl Session {
    pub fn new(ui: UiCx, play: &PlaybackSlice) -> Self {
        let original = Settings {
            range: play.loop_range,
            speed: play.dsp.speed,
            pitch: play.dsp.pitch_semitones,
        };
        Self {
            ui,
            play: play.play,
            original,
            start: original.range.map(|s| s.start_ms),
            end: original.range.map(|s| s.end_ms),
            speed: original.speed,
            pitch: original.pitch,
            anchor: None,
            lines: None,
        }
    }

    fn send(&self, intent: PlaybackIntent) {
        self.ui.engine.dispatch(Intent::Playback(intent));
    }

    fn update_loop(&self) {
        let range = self
            .start
            .zip(self.end)
            .map(|(start_ms, end_ms)| Span { start_ms, end_ms });
        self.send(PlaybackIntent::SetLoop { range });
    }

    pub fn marked(&self, index: usize, line: Span) -> bool {
        if let Some((first, last)) = self.lines {
            return (first..=last).contains(&index);
        }
        self.start
            .zip(self.end)
            .is_some_and(|(start, end)| line.start_ms < end && line.end_ms > start)
    }

    pub fn select(&mut self, index: usize, line: Span, extend: bool) -> Option<u32> {
        if extend && let Some((first, anchor)) = self.anchor {
            let start = line.start_ms.min(anchor.start_ms);
            let end = line.end_ms.max(anchor.end_ms);
            if end > start {
                self.lines = Some((first.min(index), first.max(index)));
                self.start = Some(start);
                self.end = Some(end);
                self.update_loop();
                return Some(start);
            }
        }
        self.anchor = Some((index, line));
        self.lines = Some((index, index));
        self.start = Some(line.start_ms);
        if self.end.take().is_some() {
            self.update_loop();
        }
        None
    }

    pub fn mark_now(&mut self, start: bool) -> Option<u32> {
        let play = self.ui.engine.slices().playback.borrow().clone();
        let now = play.position_at(self.ui.engine.mono_ms()).min(play.duration_ms);
        self.lines = None;
        self.anchor = None;
        if start {
            self.start = Some(now);
            self.end = None;
        } else {
            let from = self.start.unwrap_or(0);
            if now <= from {
                return None;
            }
            self.start = Some(from);
            self.end = Some(now);
        }
        self.update_loop();
        self.end.and(self.start)
    }

    pub fn step(&mut self, control: Control, direction: i32) {
        match control {
            Control::Speed => {
                self.speed = ((self.speed * 20.0).round() + direction as f32).clamp(10.0, 40.0) / 20.0;
                self.send(PlaybackIntent::SetSpeed { value: self.speed });
            }
            Control::Pitch => {
                self.pitch = (self.pitch + direction as f32).clamp(-12.0, 12.0);
                self.send(PlaybackIntent::SetPitch { semitones: self.pitch });
            }
            Control::Start | Control::End => {
                let Some((start, end)) = self.start.zip(self.end) else {
                    return;
                };
                let duration = self.ui.engine.slices().playback.borrow().duration_ms;
                if matches!(control, Control::Start) {
                    let next = start.saturating_add_signed(direction * 10);
                    if next < end {
                        self.start = Some(next);
                    }
                } else {
                    let next = end.saturating_add_signed(direction * 10).min(duration);
                    if next > start {
                        self.end = Some(next);
                    }
                }
                self.update_loop();
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // A previous song's loop must never be installed on its successor.
        if self.ui.engine.slices().playback.borrow().play == self.play {
            self.send(PlaybackIntent::SetLoop {
                range: self.original.range,
            });
        }
        self.send(PlaybackIntent::SetSpeed {
            value: self.original.speed,
        });
        self.send(PlaybackIntent::SetPitch {
            semitones: self.original.pitch,
        });
    }
}
