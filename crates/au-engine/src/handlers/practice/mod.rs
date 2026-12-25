//! A loop belongs to one play. The sleep timer belongs to this session. Only trims go to the library.

mod output;

use au_contracts::audio::Span;
use au_contracts::engine::{Intent, LibraryIntent, PlayStatus, PlaybackIntent, PlaybackSlice, SleepMode, SleepState};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::LyricLine;
use au_contracts::rt::TaskHandle;
use au_store::library::LibraryRepo;

pub(crate) use self::output::Output;
use super::playback;
use crate::spine::{EngineCx, unfilled};

/// The player already has a monotonic alarm and serializes every call to the backend.
pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// Select from the first sung word through the last line, with a short lead-in.
/// Pass this span straight to `SetLoop`. Manual A–B marks get no extra padding.
pub fn loop_of_lines(first: &LyricLine, last: &LyricLine, duration_ms: u32) -> Span {
    let word = first.words.first().map_or(first.start_ms, |word| word.start_ms);
    Span {
        start_ms: word.saturating_sub(150),
        end_ms: last.end_ms.min(duration_ms),
    }
}

pub(crate) async fn handle(cx: &EngineCx, intent: Intent) -> Result<(), CoreError> {
    let playback = &cx.slices.playback;
    match intent {
        Intent::Playback(PlaybackIntent::SetLoop { range }) => {
            let now = playback.get();
            if let Some(span) = range {
                if now.track.is_none() || span.start_ms >= span.end_ms || span.end_ms > now.duration_ms {
                    return Err(CoreError::new(ErrorCode::InvalidInput, "loop outside the song"));
                }
                // A change of song between here and the seek invalidates both the range and the seek.
                playback.update(|slice| {
                    if slice.play == now.play {
                        slice.loop_range = range;
                    }
                });
                let position = now.position_at(cx.rt.mono_ms());
                if !(span.start_ms..span.end_ms).contains(&position) {
                    let seek = PlaybackIntent::SeekTo {
                        ms: span.start_ms,
                        play: now.play,
                        sequence: 0,
                    };
                    playback::handle(cx, seek).await?;
                }
            } else {
                playback.update(|slice| slice.loop_range = None);
            }
        }
        Intent::Playback(PlaybackIntent::Sleep { mode }) => {
            let ends_at_mono_ms = match mode {
                SleepMode::After { minutes } => Some(cx.rt.mono_ms().saturating_add(u64::from(minutes) * 60_000)),
                SleepMode::Off | SleepMode::EndOfTrack | SleepMode::EndOfQueue => None,
                _ => return unfilled(),
            };
            let sleep = (mode != SleepMode::Off).then_some(SleepState { mode, ends_at_mono_ms });
            playback.update(|slice| slice.sleep = sleep);
        }
        Intent::Playback(PlaybackIntent::StopAfterCurrent { on }) => {
            playback.update(|slice| slice.stop_after_current = on);
        }
        Intent::Library(LibraryIntent::SetTrim { track, trim }) => {
            let repo = LibraryRepo::new(cx.db()?.clone());
            let duration = repo.track(track).await?.duration_ms;
            let end = trim.end_ms.unwrap_or(duration);
            if end > duration || end.saturating_sub(trim.start_ms) < 5_000 {
                return Err(CoreError::new(
                    ErrorCode::InvalidInput,
                    "trim must leave at least five seconds",
                ));
            }
            repo.set_trim(track, trim).await?;
            cx.slices.library.update(|slice| slice.revision += 1);
        }
        _ => return unfilled(),
    }
    playback::look_again(cx);
    Ok(())
}

/// Pressing play can be a cancellation even when the song is already playing, so watching status isn't enough.
pub(crate) fn resume(cx: &EngineCx) {
    if let Some(sleep) = cx.slices.playback.get().sleep
        && sleep.ends_at_mono_ms.is_some()
    {
        clear_timer(cx, sleep);
    }
}

/// A replacement timer or a cancellation can race the alarm on another thread.
fn clear_timer(cx: &EngineCx, expected: SleepState) -> bool {
    let mut cleared = false;
    cx.slices.playback.update(|slice| {
        if slice.sleep == Some(expected) {
            slice.sleep = None;
            cleared = true;
        }
    });
    if cleared {
        playback::look_again(cx);
    }
    cleared
}

/// Run inside the same publication that changes the song. No screen sees the new song with the old A–B marks.
pub(crate) fn follow(slice: &mut PlaybackSlice, play: u64, status: PlayStatus) {
    let stopped = status != slice.status && matches!(status, PlayStatus::Idle | PlayStatus::Failed);
    if slice.play != play || stopped {
        slice.loop_range = None;
        slice.stop_after_current = false;
        if let Some(sleep) = slice.sleep
            && (sleep.mode == SleepMode::EndOfTrack || (stopped && sleep.mode == SleepMode::EndOfQueue))
        {
            slice.sleep = None;
        }
    }
}
