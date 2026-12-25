use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use au_contracts::engine::{PlayStatus, PlaybackSlice};
use au_contracts::widget::{Block, Live, NumberValue, TextValue};
use au_ui_kit::visualizer::{DisplayFrame, Style, spectrum};
use gpui_kit::{AnyElement, Bounds, Context, Hsla, Pixels, Window};

use super::render::Part;

/// Values on the playback clock, in seconds or fractions. No new widget frame is needed.
pub fn live_number(value: Live, play: &PlaybackSlice, now: u64) -> f32 {
    let position = play.position_at(now);
    match value {
        Live::Position => position as f32 / 1000.,
        Live::Left => play.duration_ms.saturating_sub(position) as f32 / 1000.,
        Live::Progress => progress(play, position),
        Live::Volume => play.dsp.volume,
        Live::Sleep => {
            play.sleep
                .and_then(|s| s.ends_at_mono_ms)
                .unwrap_or(now)
                .saturating_sub(now) as f32
                / 1000.
        }
        Live::Clock => {
            let time = jiff::ZonedDateTime::now();
            f32::from(time.hour()) * 3600. + f32::from(time.minute()) * 60. + f32::from(time.second())
        }
        _ => 0.,
    }
}

/// How much of the song is over. Nothing of it while its length is not known.
pub(super) fn progress(play: &PlaybackSlice, position: u32) -> f32 {
    if play.duration_ms == 0 {
        return 0.;
    }
    position as f32 / play.duration_ms as f32
}

/// The song was chosen and there is no sound of it yet.
fn waiting(play: &PlaybackSlice) -> bool {
    matches!(play.status, PlayStatus::Loading | PlayStatus::Buffering)
}

/// A gauge that fills and empties, for as long as nobody knows how long it takes.
fn breath(now: u64) -> f32 {
    let turn = (now % 1_600) as f32 / 1_600.;
    0.5 - 0.5 * (turn * std::f32::consts::TAU).cos()
}

pub(super) fn source(block: &Block) -> Option<Live> {
    match block {
        Block::Text {
            value: TextValue::Live(live),
            ..
        }
        | Block::Ring {
            value: NumberValue::Live(live),
            ..
        }
        | Block::Bar {
            value: NumberValue::Live(live),
            ..
        } => Some(*live),
        _ => None,
    }
}

pub(super) fn text(live: Live, number: f32) -> String {
    let seconds = number as u32;
    match live {
        Live::Clock => format!("{:02}:{:02}", seconds / 3600, seconds % 3600 / 60),
        Live::Position | Live::Left | Live::Sleep => format!("{}:{:02}", seconds / 60, seconds % 60),
        _ => format!("{:.0}%", number * 100.),
    }
}

/// Measure the same smoothed bands as the visualisers, once painted, for the next frame.
struct Meter {
    level: Rc<Cell<f32>>,
    beat: Rc<Cell<f32>>,
}

impl Style for Meter {
    fn paint(&self, frame: &DisplayFrame, _: Bounds<Pixels>, _: u8, _: f32, _: [Hsla; 3], _: &mut Window) {
        self.level
            .set(frame.bars().iter().copied().fold(0., f32::max).clamp(0., 1.));
        self.beat
            .set(frame.bars().iter().take(8).copied().fold(0., f32::max).clamp(0., 1.));
    }
}

impl Part {
    pub fn meter(&self) -> AnyElement {
        spectrum(
            Meter {
                level: self.level.clone(),
                beat: self.beat.clone(),
            },
            1,
            1.,
            None,
        )
    }

    pub fn number(&self, value: Live) -> f32 {
        let number = match value {
            Live::Level => self.level.get(),
            Live::Beat => self.beat.get(),
            _ => {
                let play = self.ui.engine.slices().playback.borrow();
                let now = self.ui.engine.mono_ms();
                if value == Live::Progress && self.data.style.animate && waiting(&play) {
                    breath(now)
                } else {
                    live_number(value, &play, now)
                }
            }
        };
        self.data.sample.set(number);
        number
    }

    pub fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let block = &self.data.node.block;
        let live = source(block);
        if live.is_none()
            && !matches!(
                block,
                Block::Lyric { .. }
                    | Block::Slider {
                        of: au_contracts::widget::Bind::Position,
                        ..
                    }
            )
        {
            return false;
        }
        if !window.is_visible() {
            self.tick = None;
            return false;
        }
        let play = self.ui.engine.slices().playback.borrow().clone();
        let delay_ms = match live {
            Some(Live::Clock) => Some(60_000 - (self.number(Live::Clock) as u64 % 60) * 1000),
            Some(Live::Sleep) if play.sleep.and_then(|s| s.ends_at_mono_ms).is_some() => Some(1000),
            _ => None,
        };
        if let Some(delay) = delay_ms {
            if self.tick.is_none() {
                self.tick = Some(cx.spawn(async move |part, cx| {
                    cx.background_executor().timer(Duration::from_millis(delay)).await;
                    let _ = part.update(cx, |part, cx| {
                        part.tick = None;
                        cx.notify();
                    });
                }));
            }
        } else {
            self.tick = None;
        }
        let moving = play.status == PlayStatus::Playing || (live == Some(Live::Progress) && waiting(&play));
        moving
            && self.data.style.animate
            && matches!(live, None | Some(Live::Position | Live::Left | Live::Progress))
    }
}
