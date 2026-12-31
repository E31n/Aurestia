//! The sleep menu owns its clock only while the countdown row is on screen.

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{EngineApi, PlayStatus, PlaybackSlice, QueueSlice, SleepMode};
use au_ui_kit::controls::PopupMenuItem;
use au_ui_kit::{follow, follow_when, t};
use gpui_kit::{
    Context, InteractiveElement as _, ParentElement, Role, StatefulInteractiveElement as _, Styled, Subscription, Task,
    div, px, text,
};

use super::parts::{format_seconds, tabular};

pub(super) fn countdown(engine: Arc<dyn EngineApi>) -> PopupMenuItem {
    PopupMenuItem::element(move |window, cx| {
        // Overflow submenus are built eagerly. Only a rendered row needs subscriptions or a timer.
        let clock = window.use_keyed_state("sleep-countdown", cx, |window, cx| {
            follow_when(
                &engine.slices().playback,
                cx,
                |old, new| {
                    old.sleep != new.sleep
                        || matches!(
                            new.sleep.map(|s| s.mode),
                            Some(SleepMode::EndOfTrack | SleepMode::EndOfQueue)
                        )
                },
                |_: &mut Clock, _, _| {},
            );
            follow(&engine.slices().queue, cx, |_, _, _| {});
            let visibility = cx.observe_window_visibility(window, |clock, visible, _, cx| {
                if !visible.is_visible() {
                    clock.tick = None;
                }
                cx.notify();
            });
            Clock {
                _visibility: visibility,
                tick: None,
            }
        });
        let now = engine.mono_ms();
        let play = engine.slices().playback.borrow();
        let mode = play.sleep.map_or(SleepMode::Off, |s| s.mode);
        let (label, wait) = match remaining(&play, &engine.slices().queue.borrow(), now) {
            Some((ms, wait)) if matches!(mode, SleepMode::After { .. }) => {
                (t!("bar.sleep-left", minutes = ms.div_ceil(60_000)), wait)
            }
            Some((ms, wait)) => (
                t!("bar.sleep-time-left", time = format_seconds(ms.div_ceil(1000))),
                wait,
            ),
            None if mode == SleepMode::Off => (t!("bar.sleep-off"), None),
            None => (t!("bar.sleep-unknown"), None),
        };
        let wait = wait.filter(|_| window.visibility().is_visible());
        clock.update(cx, |clock, cx| clock.schedule(now, wait, cx));
        div()
            .id("shell-sleep-countdown")
            .role(Role::Timer)
            .aria_label(label.clone())
            .min_h(px(38.))
            .px(px(6.))
            .flex()
            .items_center()
            .text_size(px(14.))
            .font_features(tabular())
            .child(text!(label))
    })
    .disabled(true)
}

struct Clock {
    _visibility: Subscription,
    tick: Option<(u64, Task<()>)>,
}

impl Clock {
    fn schedule(&mut self, now: u64, wait: Option<u64>, cx: &mut Context<Self>) {
        let Some(ms) = wait else {
            self.tick = None;
            return;
        };
        let due = now.saturating_add(ms);
        if self.tick.as_ref().is_some_and(|(at, _)| *at == due) {
            return;
        }
        let task = cx.spawn(async move |clock, cx| {
            cx.background_executor().timer(Duration::from_millis(ms)).await;
            let _ = clock.update(cx, |clock, cx| {
                clock.tick = None;
                cx.notify();
            });
        });
        self.tick = Some((due, task));
    }
}

/// Wall-clock milliseconds left and the delay until the displayed unit changes.
fn remaining(play: &PlaybackSlice, queue: &QueueSlice, now: u64) -> Option<(u64, Option<u64>)> {
    let sleep = play.sleep?;
    let (left, unit, ticking) = match sleep.mode {
        SleepMode::After { .. } => (sleep.ends_at_mono_ms?.saturating_sub(now), 60_000, true),
        SleepMode::EndOfTrack | SleepMode::EndOfQueue => {
            let speed = play.dsp.speed;
            if play.duration_ms == 0 || play.loop_range.is_some() || !speed.is_finite() || speed <= 0.0 {
                return None;
            }
            let end = play
                .loaded_trim
                .or_else(|| play.track.as_ref().map(|track| track.trim))
                .and_then(|cut| cut.end_ms)
                .unwrap_or(play.duration_ms);
            let current = end.min(play.duration_ms).saturating_sub(play.position_at(now));
            let mut media = u64::from(current);
            if sleep.mode == SleepMode::EndOfQueue {
                let item = queue.current.as_ref()?;
                let count = queue.count.checked_sub(queue.place?)?.checked_sub(1)?;
                // A nonempty tail with an unknown duration has no aggregate, even beyond the preview.
                if play.track.as_ref().is_some_and(|track| track.id != item.track)
                    || (count as usize).min(QueueSlice::NEXT_LIMIT) != queue.next.len()
                    || queue.next.iter().any(|item| item.duration_ms == 0)
                    || (count > 0 && queue.after_current_ms == 0)
                {
                    return None;
                }
                media = media.saturating_add(queue.after_current_ms);
            }
            let left = (media as f64 / f64::from(speed)).ceil() as u64;
            (left, 1000, play.status == PlayStatus::Playing && current > 0)
        }
        _ => return None,
    };
    let wait = (ticking && left > 0).then(|| (left - 1) % unit + 1);
    Some((left, wait))
}

#[cfg(test)]
mod tests {
    use au_contracts::engine::{QueueItem, SleepState};
    use au_contracts::ids::TrackId;

    use super::*;

    fn playback(mode: SleepMode) -> PlaybackSlice {
        let mut play = PlaybackSlice {
            sleep: Some(SleepState {
                mode,
                ends_at_mono_ms: None,
            }),
            status: PlayStatus::Playing,
            duration_ms: 60_000,
            position_ms: 30_000,
            ..PlaybackSlice::default()
        };
        play.dsp.speed = 1.5;
        play
    }

    #[test]
    fn only_a_running_countdown_wakes_at_the_next_display_change() {
        let mut play = playback(SleepMode::EndOfTrack);
        let queue = QueueSlice::default();
        assert_eq!(remaining(&play, &queue, 750), Some((19_250, Some(250))));
        play.status = PlayStatus::Paused;
        assert_eq!(remaining(&play, &queue, 750), Some((20_000, None)));
        play.sleep = Some(SleepState {
            mode: SleepMode::After { minutes: 15 },
            ends_at_mono_ms: Some(61_000),
        });
        assert_eq!(remaining(&play, &queue, 750), Some((60_250, Some(250))));
        assert_eq!(remaining(&play, &queue, 61_000), Some((0, None)));
        play.sleep = None;
        assert_eq!(remaining(&play, &queue, 750), None);
    }

    fn item(id: u32) -> QueueItem {
        QueueItem {
            ordinal: id,
            track: TrackId(i64::from(id)),
            title: String::new(),
            artist: String::new(),
            cover: None,
            duration_ms: 90_000,
            origin: Default::default(),
        }
    }

    #[test]
    fn queue_time_uses_the_complete_total_beyond_the_preview() {
        let play = playback(SleepMode::EndOfQueue);
        let mut queue = QueueSlice {
            count: 52,
            current: Some(item(0)),
            place: Some(0),
            next: (1..=50).map(item).collect(),
            after_current_ms: 51 * 90_000,
            ..QueueSlice::default()
        };
        assert_eq!(remaining(&play, &queue, 0), Some((3_080_000, Some(1_000))));
        queue.after_current_ms = 0;
        assert_eq!(remaining(&play, &queue, 0), None);
    }

    #[test]
    fn queue_time_requires_known_lengths_for_every_remaining_song() {
        let mut play = playback(SleepMode::EndOfQueue);
        let mut queue = QueueSlice {
            count: 3,
            current: Some(item(1)),
            place: Some(1),
            next: vec![item(2)],
            after_current_ms: 90_000,
            ..QueueSlice::default()
        };
        assert_eq!(remaining(&play, &queue, 1_000), Some((79_000, Some(1_000))));
        play.position_ms = play.duration_ms;
        assert_eq!(remaining(&play, &queue, 1_000), Some((60_000, None)));
        play.position_ms = 30_000;
        queue.count = 4;
        assert_eq!(remaining(&play, &queue, 0), None);
        queue.count = 3;
        queue.next[0].duration_ms = 0;
        assert_eq!(remaining(&play, &queue, 0), None);
        queue.next.clear();
        queue.count = 2;
        queue.after_current_ms = 0;
        assert_eq!(remaining(&play, &queue, 0), Some((20_000, Some(1_000))));
        play.duration_ms = 0;
        assert_eq!(remaining(&play, &queue, 0), None);
    }
}
