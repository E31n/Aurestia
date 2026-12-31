use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use au_contracts::engine::{PlayStatus, PlaybackSlice};
use au_contracts::lyrics::SyncLevel;
use au_contracts::widget::{Block, Live, NumberValue, TextValue};
use au_lyrics::timing::Timing;
use au_ui_kit::visualizer::{DisplayFrame, Style, widget_spectrum};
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

/// Text displays whole seconds. Wake on the first millisecond that can
/// change a digit, accounting for the opposite rounding of time remaining.
fn next_second(live: Live, play: &PlaybackSlice, position: u32) -> Option<u64> {
    if play.status != PlayStatus::Playing || position >= play.duration_ms {
        return None;
    }
    let delta = match live {
        Live::Position => 1000 - position % 1000,
        Live::Left => (play.duration_ms - position) % 1000 + 1,
        _ => return None,
    };
    Some(wall_delay(play, position, delta))
}

fn wall_delay(play: &PlaybackSlice, position: u32, mut delta: u32) -> u64 {
    if let Some(span) = play.loop_range
        && span.start_ms < span.end_ms
        && span.end_ms <= play.duration_ms
        && position < span.end_ms
    {
        delta = delta.min(span.end_ms - position);
    }
    (f64::from(delta) / f64::from(play.dsp.speed.max(0.01))).ceil() as u64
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
        widget_spectrum(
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
        let now = self.ui.engine.mono_ms();
        let position = play.position_at(now);
        let mut moving = self.data.style.animate && play.status == PlayStatus::Playing;
        let delay_ms = match live {
            Some(Live::Clock) => {
                let time = jiff::ZonedDateTime::now();
                Some(60_000 - time.second() as u64 * 1000 - time.millisecond() as u64)
            }
            Some(Live::Sleep) => play
                .sleep
                .and_then(|s| s.ends_at_mono_ms)
                .map(|end| end.saturating_sub(now))
                .filter(|left| *left >= 1000)
                .map(|left| left % 1000 + 1),
            Some(value @ (Live::Position | Live::Left)) if matches!(block, Block::Text { .. }) => {
                moving = false;
                next_second(value, &play, position)
            }
            None if matches!(block, Block::Lyric { .. }) => {
                let lyrics = self.ui.engine.slices().lyrics.borrow();
                let doc = lyrics
                    .doc
                    .as_ref()
                    .filter(|_| lyrics.track == play.track.as_ref().map(|t| t.id));
                match doc.map(|doc| (doc, doc.sync)) {
                    Some((_, SyncLevel::Word)) => None,
                    Some((doc, SyncLevel::Line)) if moving => {
                        moving = false;
                        Timing::new(doc.clone(), lyrics.offset_ms)
                            .next_change(position)
                            .map(|next| wall_delay(&play, position, next - position))
                    }
                    _ => {
                        moving = false;
                        None
                    }
                }
            }
            _ => None,
        };
        if let Some(delay) = delay_ms {
            let due = now.saturating_add(delay);
            if self.tick.as_ref().is_none_or(|(old, _)| old.abs_diff(due) > 2) {
                self.tick = Some((
                    due,
                    cx.spawn(async move |part, cx| {
                        cx.background_executor().timer(Duration::from_millis(delay)).await;
                        let _ = part.update(cx, |part, cx| {
                            part.tick = None;
                            cx.notify();
                        });
                    }),
                ));
            }
        } else {
            self.tick = None;
        }
        if live == Some(Live::Progress) && waiting(&play) {
            return self.data.style.animate;
        }
        moving && matches!(live, None | Some(Live::Position | Live::Left | Live::Progress))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use au_contracts::audio::Span;

    #[test]
    fn text_timer_respects_countdown_speed_pause_and_loop_wrap() {
        let mut play = PlaybackSlice {
            status: PlayStatus::Playing,
            duration_ms: 10_000,
            ..Default::default()
        };
        assert_eq!(next_second(Live::Position, &play, 1200), Some(800));
        assert_eq!(next_second(Live::Left, &play, 1200), Some(801));
        assert_eq!(next_second(Live::Left, &play, 2000), Some(1));
        play.dsp.speed = 2.;
        assert_eq!(next_second(Live::Position, &play, 1200), Some(400));
        play.loop_range = Some(Span {
            start_ms: 500,
            end_ms: 1500,
        });
        assert_eq!(next_second(Live::Position, &play, 1200), Some(150));
        assert_eq!(next_second(Live::Position, &play, 10_000), None);
        play.status = PlayStatus::Paused;
        assert_eq!(next_second(Live::Left, &play, 1200), None);
    }
}
