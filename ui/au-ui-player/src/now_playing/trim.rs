//! The marks are in whole-song time. Only Save changes the library.

use au_contracts::engine::{Intent, LibraryIntent, PlayStatus, PlaybackIntent, PlaybackSlice};
use au_contracts::ids::TrackId;
use au_contracts::model::Trim;
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconSized as _, PopupMenu, RangeHandle, RangeMarks, Sizable as _, button,
    icon_button, menu_item, range_marks,
};
use au_ui_kit::{IconName, t};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    TestSupportExt as _, div, px, relative,
};

use super::NowPlaying;
use super::layout::SeekStyle;
use super::page::Page;

const MIN_MS: u32 = 5_000;
const PREVIEW_MS: u32 = 2_000;

#[derive(Clone, Copy)]
pub(super) struct Trimming {
    track: TrackId,
    from_ms: u32,
    to_ms: u32,
    duration: u32,
    preview: Option<Preview>,
    pub(super) dragging: bool,
}

#[derive(Clone, Copy)]
struct Preview {
    play: u64,
    sequence: u64,
    stop_ms: u32,
    started: bool,
}

impl Trimming {
    fn new(slice: &PlaybackSlice) -> Option<Self> {
        let track = slice.track.as_ref()?;
        let duration = slice.duration_ms;
        if duration <= MIN_MS {
            return None;
        }
        let to_ms = track.trim.end_ms.unwrap_or(duration).clamp(MIN_MS, duration);
        Some(Self {
            track: track.id,
            from_ms: track.trim.start_ms.min(to_ms - MIN_MS),
            to_ms,
            duration,
            preview: None,
            dragging: false,
        })
    }

    fn selection(self) -> Trim {
        Trim {
            start_ms: self.from_ms,
            end_ms: (self.to_ms < self.duration).then_some(self.to_ms),
        }
    }

    fn changed(self, saved: Trim) -> bool {
        self.from_ms != saved.start_ms || self.to_ms != saved.end_ms.unwrap_or(self.duration)
    }

    fn set(&mut self, which: RangeHandle, ms: u32) {
        self.preview = None;
        match which {
            RangeHandle::Start => self.from_ms = ms.min(self.to_ms - MIN_MS),
            RangeHandle::End => self.to_ms = ms.clamp(self.from_ms + MIN_MS, self.duration),
        }
    }

    fn listen_range(self, which: RangeHandle, saved: Trim) -> Option<(u32, u32)> {
        // The decoder still enforces the saved cut until the next load.
        // Give Pause a frame to reach the decoder before it advances to the next song.
        let loaded_end = saved.end_ms.unwrap_or(self.duration).min(self.duration);
        let limit = loaded_end.saturating_sub(50);
        if self.from_ms.max(saved.start_ms) >= self.to_ms.min(limit) {
            return None;
        }
        let mark = match which {
            RangeHandle::Start => self.from_ms,
            RangeHandle::End => self.to_ms,
        };
        if !(saved.start_ms..=loaded_end).contains(&mark) {
            return None;
        }
        // Shift the whole window inward at either edge of the playable audio.
        let start = mark
            .saturating_sub(PREVIEW_MS / 2)
            .min(limit.saturating_sub(PREVIEW_MS))
            .max(saved.start_ms);
        Some((start, start.saturating_add(PREVIEW_MS).min(limit)))
    }
}

#[derive(Clone, Copy)]
enum Action {
    Here(RangeHandle),
    Listen(RangeHandle),
    Whole,
    Cancel,
    Save,
}

impl NowPlaying {
    fn start_trim(&mut self, id: TrackId, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().playback.borrow();
        if let Some(edit) = Trimming::new(&slice).filter(|edit| edit.track == id) {
            self.trimming = Some(edit);
            cx.notify();
        }
    }

    pub(super) fn cancel_trim(&mut self, cx: &mut Context<Self>) -> bool {
        if self.trimming.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn stop_preview(&mut self) {
        if let Some(edit) = &mut self.trimming {
            edit.preview = None;
        }
    }

    fn save_trim(&mut self, track: TrackId, trim: Trim, cx: &mut Context<Self>) {
        if self
            .ui
            .engine
            .slices()
            .playback
            .borrow()
            .track
            .as_ref()
            .is_some_and(|song| song.id == track)
        {
            self.ui
                .engine
                .dispatch(Intent::Library(LibraryIntent::SetTrim { track, trim }));
        }
        self.cancel_trim(cx);
    }

    fn trim_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let Some(edit) = &mut self.trimming else { return };
        let Some(track) = slice.track.as_ref().filter(|song| song.id == edit.track) else {
            self.cancel_trim(cx);
            return;
        };
        edit.preview = None;
        match action {
            Action::Here(which) => {
                let ms = self.playhead.at(&slice, self.ui.engine.mono_ms());
                edit.set(which, ms);
            }
            Action::Listen(which) => {
                if let Some((ms, stop_ms)) = edit.listen_range(which, slice.loaded_trim.unwrap_or(track.trim)) {
                    let play = slice.play;
                    let sequence = self.ui.engine.next_seek_sequence();
                    edit.preview = Some(Preview {
                        play,
                        sequence,
                        stop_ms,
                        started: false,
                    });
                    self.ui
                        .engine
                        .dispatch(Intent::Playback(PlaybackIntent::SeekTo { ms, play, sequence }));
                    self.ui.engine.dispatch(Intent::Playback(PlaybackIntent::Play));
                }
            }
            Action::Whole => {
                edit.from_ms = 0;
                edit.to_ms = edit.duration;
            }
            Action::Cancel => {
                self.cancel_trim(cx);
                return;
            }
            Action::Save => {
                if edit.changed(track.trim) {
                    let trim = edit.selection();
                    self.save_trim(track.id, trim, cx);
                }
                return;
            }
        }
        cx.notify();
    }

    /// The next page tick also wakes at the preview end, even between whole seconds.
    pub(super) fn preview_end(&mut self, slice: &PlaybackSlice, position: u32) -> Option<u32> {
        let edit = self.trimming.as_mut()?;
        if slice.track.as_ref().map(|song| song.id) != Some(edit.track) || edit.duration != slice.duration_ms {
            self.trimming = None;
            return None;
        }
        let preview = edit.preview.as_mut()?;
        if slice.play != preview.play
            || slice.seek_sequence > preview.sequence
            || (preview.started && slice.status == PlayStatus::Paused)
        {
            edit.preview = None;
            return None;
        }
        // The old position can already lie beyond the new end.
        if slice.seek_sequence < preview.sequence || slice.status != PlayStatus::Playing {
            return None;
        }
        preview.started = true;
        let end = preview.stop_ms;
        if position >= end {
            edit.preview = None;
            self.ui.engine.dispatch(Intent::Playback(PlaybackIntent::Pause));
            return None;
        }
        Some(end)
    }
}

impl Page<'_> {
    pub(super) fn trim_menu(&self) -> impl Fn(PopupMenu) -> PopupMenu + use<> {
        let weak = self.weak.clone();
        let id = self.track.id;
        let available = self.slice.duration_ms > MIN_MS
            && matches!(
                self.slice.status,
                PlayStatus::Playing | PlayStatus::Paused | PlayStatus::Buffering
            )
            && self.trimming.is_none();
        let trimmed = self.track.trim != Trim::default();
        move |mut menu| {
            if !available {
                return menu;
            }
            let start = weak.clone();
            menu = menu.item(menu_item(t!("now_playing.trim"), IconName::Scissors, move |_, cx| {
                let _ = start.update(cx, |view, cx| view.start_trim(id, cx));
            }));
            if trimmed {
                let reset = weak.clone();
                menu = menu.item(menu_item(t!("now_playing.untrim"), IconName::UndoLeft, move |_, cx| {
                    let _ = reset.update(cx, |view, cx| view.save_trim(id, Trim::default(), cx));
                }));
            }
            menu
        }
    }

    // Normally the waveform only draws its playhead on hover or focus.
    pub(super) fn trim_playhead(&self) -> Option<AnyElement> {
        let edit = self.trimming?;
        if self.config.seek_look != SeekStyle::Waveform || self.waveform.is_none() {
            return None;
        }
        let share = self.position.min(edit.duration) as f32 / edit.duration as f32;
        Some(
            div()
                .absolute()
                .top_0()
                .left(relative(if self.rtl { 1.0 - share } else { share }))
                .ml(px(-1.0))
                .w(px(2.0))
                .h_full()
                .rounded_full()
                .bg(self.tokens.accent_fill())
                .into_any_element(),
        )
    }

    pub(super) fn trim_marks(&self) -> Option<RangeMarks> {
        let edit = self.trimming.or_else(|| Trimming::new(self.slice))?;
        if self.trimming.is_none() && edit.selection() == Trim::default() {
            return None;
        }
        let duration = f64::from(edit.duration);
        let shares = (f64::from(edit.from_ms) / duration, f64::from(edit.to_ms) / duration);
        let marks = range_marks(
            "now-playing-trim",
            shares,
            [t!("now_playing.trim-start"), t!("now_playing.trim-end")],
            f64::from(MIN_MS) / duration,
        );
        if self.trimming.is_none() {
            return Some(marks);
        }
        let weak = self.weak.clone();
        Some(
            marks
                .step(100.0 / duration)
                .time(move |share| {
                    let ms = (share * duration).round() as u32;
                    format!("{}:{:02}.{}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10).into()
                })
                .on_move(move |which, share, finished, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        if let Some(edit) = &mut view.trimming {
                            edit.dragging = !finished;
                            edit.set(which, (share * duration).round() as u32);
                            cx.notify();
                        }
                    });
                }),
        )
    }

    pub(super) fn trim_row(&self) -> Option<AnyElement> {
        let edit = self.trimming?;
        let control = |id: &'static str, label: SharedString, action: Action| {
            let weak = self.weak.clone();
            button(id, label).small().compact().on_click(move |_, _, cx| {
                let _ = weak.update(cx, |view, cx| view.trim_action(action, cx));
            })
        };
        // Wrap each play button together with the marker it previews.
        let marker = |which| {
            let (here, label, listen, hint) = match which {
                RangeHandle::Start => (
                    "trim-start-here",
                    t!("now_playing.trim-start-here"),
                    "trim-listen-start",
                    t!("now_playing.trim-listen-start"),
                ),
                RangeHandle::End => (
                    "trim-end-here",
                    t!("now_playing.trim-end-here"),
                    "trim-listen-end",
                    t!("now_playing.trim-listen-end"),
                ),
            };
            let available = edit
                .listen_range(which, self.slice.loaded_trim.unwrap_or(self.track.trim))
                .is_some();
            let hint = if available {
                hint
            } else {
                t!("now_playing.trim-outside-cut")
            };
            let weak = self.weak.clone();
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .child(control(here, label, Action::Here(which)))
                .child(
                    icon_button(listen, IconName::Play, hint)
                        .sized(px(28.), px(15.))
                        .disabled(!available)
                        .on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |view, cx| view.trim_action(Action::Listen(which), cx));
                        }),
                )
        };
        let mut row = div()
            .id("now-playing-trim-row")
            .test_support()
            .w_full()
            .flex()
            .flex_wrap()
            .justify_center()
            .items_center()
            .gap(px(4.0))
            .child(marker(RangeHandle::Start))
            .child(marker(RangeHandle::End));
        if edit.selection() != Trim::default() {
            row = row.child(control("trim-whole", t!("now_playing.trim-whole"), Action::Whole));
        }
        Some(
            row.child(control("trim-cancel", t!("now_playing.trim-cancel"), Action::Cancel))
                .child(
                    control("trim-save", t!("now_playing.trim-save"), Action::Save)
                        .primary()
                        .disabled(!edit.changed(self.track.trim)),
                )
                .into_any_element(),
        )
    }
}
