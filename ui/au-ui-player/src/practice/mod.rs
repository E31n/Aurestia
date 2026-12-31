//! Practising a song on its lyrics: a part that repeats, its speed and its pitch.

use au_contracts::audio::Span;
use au_contracts::engine::{Intent, LibraryIntent, PlaybackIntent, PlaybackSlice};
use au_contracts::lyrics::LyricsDoc;
use au_contracts::model::Trim;
use au_contracts::nav::RouteKind;
use au_lyrics::timing::loop_of_lines;
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, DropdownMenu as _, IconSized as _, Sizable as _, button, icon_button,
    menu_choice, popup_menu,
};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow_when, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, TestSupportExt as _, Window, div, px, text,
};

/// Nothing shorter repeats.
const SHORTEST_MS: u32 = 200;
/// The engine keeps at least this much of a song.
const SHORTEST_TRIM_MS: u32 = 5_000;

/// Id, spoken label and what a small button does.
type Press = (&'static str, SharedString, Box<dyn Fn(&mut App)>);

pub fn register(_: &mut Registry) {}

/// The bar under the lyrics. It lives as long as somebody practises.
pub(crate) struct Practice {
    ui: UiCx,
    /// A start that has no end yet.
    start: Option<u32>,
    play: u64,
    /// The line a part begins with, for Shift and a press on another one.
    line: Option<usize>,
    /// Of the two marks, so that the arrow keys move the one that was just set.
    focus: [FocusHandle; 2],
    _keys: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    From,
    To,
}

impl Practice {
    pub(crate) fn new(ui: UiCx, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let handle = window.window_handle();
        cx.new(|cx| {
            follow_when(
                &ui.engine.slices().playback,
                cx,
                |old, new| {
                    old.play != new.play
                        || old.loop_range != new.loop_range
                        || old.dsp.speed != new.dsp.speed
                        || old.dsp.pitch_semitones != new.dsp.pitch_semitones
                        || old.track != new.track
                        || old.duration_ms != new.duration_ms
                },
                |view: &mut Self, slice, _| {
                    if view.play != slice.play {
                        view.play = slice.play;
                        view.line = None;
                        view.start = None;
                    }
                },
            );
            let weak = cx.weak_entity();
            let keys = cx.intercept_keystrokes(move |event, window, cx| {
                let stroke = &event.keystroke;
                if window.window_handle() != handle
                    || window.default_prevented()
                    || au_ui_kit::player_keys::in_popup(event, cx)
                    || stroke.modifiers.modified()
                    || window.has_focused_input(cx)
                    || window.has_active_dialog(cx)
                    || window.has_active_sheet(cx)
                {
                    return;
                }
                let done = weak.update(cx, |view, cx| {
                    if !view.focus[0].is_rendered(window)
                        || !matches!(view.ui.nav.current(cx).kind, RouteKind::Lyrics | RouteKind::Player)
                    {
                        return false;
                    }
                    match stroke.key.as_str() {
                        "[" => view.speed(-1),
                        "]" => view.speed(1),
                        "-" => view.pitch(-1.0),
                        "=" => view.pitch(1.0),
                        _ => return false,
                    }
                    true
                });
                if matches!(done, Ok(true)) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            let play = ui.engine.slices().playback.borrow().play;
            Self {
                ui,
                play,
                start: None,
                line: None,
                focus: [cx.focus_handle().tab_stop(true), cx.focus_handle().tab_stop(true)],
                _keys: keys,
            }
        })
    }

    fn send(&self, intent: PlaybackIntent) {
        self.ui.engine.dispatch(Intent::Playback(intent));
    }

    fn repeat(&self, range: Option<Span>) {
        self.send(PlaybackIntent::SetLoop { range });
    }

    /// Repeats one line, or with `extend` everything from the line before it.
    pub(crate) fn choose(
        &mut self,
        index: usize,
        extend: bool,
        doc: &LyricsDoc,
        offset_ms: i32,
        cx: &mut Context<Self>,
    ) {
        let first = self.line.filter(|_| extend).unwrap_or(index);
        let (from, to) = (first.min(index), first.max(index));
        if !extend || self.line.is_none() {
            self.line = Some(index);
        }
        let duration = self.ui.engine.slices().playback.borrow().duration_ms;
        if let (Some(from), Some(to)) = (doc.lines.get(from), doc.lines.get(to)) {
            let span = loop_of_lines(from, to, duration);
            // The words are heard this much earlier than they are written down.
            let heard = |ms: u32| ms.saturating_add_signed(offset_ms.saturating_neg()).min(duration);
            self.set(Some(heard(span.start_ms)), Some(heard(span.end_ms)));
        }
        cx.notify();
    }

    /// Ends the repeating as well: without the bar nobody would see why the song does not go on.
    pub(crate) fn close(&self) {
        self.repeat(None);
    }

    fn set(&mut self, from: Option<u32>, to: Option<u32>) {
        match (from, to) {
            (Some(start_ms), Some(end_ms)) if end_ms >= start_ms.saturating_add(SHORTEST_MS) => {
                self.start = None;
                self.repeat(Some(Span { start_ms, end_ms }));
            }
            _ => {
                self.start = from;
                if self.ui.engine.slices().playback.borrow().loop_range.is_some() {
                    self.repeat(None);
                }
            }
        }
    }

    fn marks(&self, slice: &PlaybackSlice) -> (Option<u32>, Option<u32>) {
        match slice.loop_range {
            Some(span) => (Some(span.start_ms), Some(span.end_ms)),
            None => (self.start, None),
        }
    }

    fn mark(&mut self, which: Mark, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let now = slice.position_at(self.ui.engine.mono_ms());
        let (from, to) = self.marks(&slice);
        self.line = None;
        match which {
            Mark::From => self.set(Some(now), to.filter(|to| *to > now)),
            // Without a start it repeats from the beginning.
            Mark::To => self.set(Some(from.filter(|from| *from < now).unwrap_or(0)), Some(now)),
        }
        cx.notify();
    }

    fn nudge(&mut self, which: Mark, by_ms: i32, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let Some(Span { start_ms, end_ms }) = slice.loop_range else {
            return;
        };
        let (from, to) = match which {
            Mark::From => (start_ms.saturating_add_signed(by_ms), end_ms),
            Mark::To => (start_ms, end_ms.saturating_add_signed(by_ms).min(slice.duration_ms)),
        };
        if to >= from.saturating_add(SHORTEST_MS) {
            self.set(Some(from), Some(to));
        }
        cx.notify();
    }

    /// In steps of 5 percent.
    fn speed(&self, by: i32) {
        let now = self.ui.engine.slices().playback.borrow().dsp.speed;
        let steps = (now * 20.0).round() as i32 + by;
        let value = (steps as f32 / 20.0).clamp(0.5, 2.0);
        self.send(PlaybackIntent::SetSpeed { value });
    }

    fn pitch(&self, by: f32) {
        let now = self.ui.engine.slices().playback.borrow().dsp.pitch_semitones;
        let semitones = (now.round() + by).clamp(-12.0, 12.0);
        self.send(PlaybackIntent::SetPitch { semitones });
    }

    fn mark_button(&self, which: Mark, at: Option<u32>, cx: &Context<Self>) -> AnyElement {
        let (id, label) = match (which, at) {
            (Mark::From, None) => ("practice-from", t!("practice.from")),
            (Mark::To, None) => ("practice-to", t!("practice.to")),
            (Mark::From, Some(ms)) => ("practice-from", t!("practice.from-at", time = moment(ms))),
            (Mark::To, Some(ms)) => ("practice-to", t!("practice.to-at", time = moment(ms))),
        };
        let tokens = *Tokens::get(cx);
        let mark = if matches!(which, Mark::From) { "A" } else { "B" };
        let value = at.map(moment).unwrap_or_else(|| "–:––".into());
        button(id, format!("{mark}   {value}"))
            .ghost()
            .small()
            .h(px(32.))
            .px(px(9.))
            .rounded(px(8.))
            .bg(if at.is_some() {
                tokens.accent_soft
            } else {
                tokens.pressable(0.09)
            })
            .text_color(if at.is_some() {
                tokens.accent_soft_ink
            } else {
                tokens.ink
            })
            .accessibility_label(label.clone())
            .tooltip(format!("{label} · {}", t!("practice.nudge")))
            .track_focus(&self.focus[which as usize])
            .on_click(cx.listener(move |view, _, window, cx| {
                view.focus[which as usize].focus(window, cx);
                view.mark(which, cx);
            }))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                let step = if event.keystroke.modifiers.shift { 100 } else { 10 };
                let by = match event.keystroke.key.as_str() {
                    "left" => -step,
                    "right" => step,
                    _ => return,
                };
                view.nudge(which, by, cx);
                window.prevent_default();
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    /// Something that goes up and down in steps, with its value between the buttons.
    fn steps(name: SharedString, value: SharedString, tokens: &Tokens, less: Press, more: Press) -> AnyElement {
        let press = |(id, label, run): Press, icon| {
            icon_button(id, icon, label)
                .sized(px(28.0), px(16.0))
                .on_click(move |_, _, cx| run(cx))
        };
        div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .child(
                div()
                    .mr(px(4.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(name)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .bg(tokens.pressable(0.07))
                    .child(press(less, IconName::Minus))
                    .child(
                        div()
                            .min_w(px(40.0))
                            .text_center()
                            .text_size(px(13.0))
                            .child(text!(value)),
                    )
                    .child(press(more, IconName::Add)),
            )
            .into_any_element()
    }

    /// Whether a part is always left out, and to make it so.
    fn trim_menu(&self, slice: &PlaybackSlice) -> Option<AnyElement> {
        let track = slice.track.as_ref()?;
        let id = track.id;
        let trimmed = track.trim != Trim::default();
        let part = slice
            .loop_range
            .filter(|span| span.end_ms.saturating_sub(span.start_ms) >= SHORTEST_TRIM_MS);
        if part.is_none() && !trimmed {
            return None;
        }
        let engine = self.ui.engine.clone();
        let menu = icon_button("practice-more", IconName::MenuDots, t!("practice.more"))
            .sized(px(28.0), px(16.0))
            .dropdown_menu(move |menu, window, _| {
                let mut menu = popup_menu(menu, window);
                if let Some(span) = part {
                    let engine = engine.clone();
                    let trim = Trim {
                        start_ms: span.start_ms,
                        end_ms: Some(span.end_ms),
                    };
                    menu = menu.item(menu_choice(t!("practice.trim")).on_click(move |_, _, _| {
                        engine.dispatch(Intent::Library(LibraryIntent::SetTrim { track: id, trim }));
                    }));
                }
                if trimmed {
                    let engine = engine.clone();
                    menu = menu.item(menu_choice(t!("practice.untrim")).on_click(move |_, _, _| {
                        let trim = Trim::default();
                        engine.dispatch(Intent::Library(LibraryIntent::SetTrim { track: id, trim }));
                    }));
                }
                menu
            });
        Some(menu.into_any_element())
    }
}

impl Render for Practice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let (from, to) = self.marks(&slice);
        let run = |weak: gpui_kit::WeakEntity<Self>, act: fn(&Self)| -> Box<dyn Fn(&mut App)> {
            Box::new(move |cx| {
                let _ = weak.update(cx, |view, _| act(view));
            })
        };
        let weak = cx.weak_entity();
        let speed = Self::steps(
            t!("practice.speed"),
            t!("practice.times", value = format!("{:.2}", slice.dsp.speed)),
            &tokens,
            (
                "practice-slower",
                t!("practice.slower"),
                run(weak.clone(), |view| view.speed(-1)),
            ),
            (
                "practice-faster",
                t!("practice.faster"),
                run(weak.clone(), |view| view.speed(1)),
            ),
        );
        let semitones = slice.dsp.pitch_semitones.round();
        let shown = if semitones == 0.0 {
            "0".to_owned()
        } else {
            format!("{semitones:+.0}")
        };
        let pitch = Self::steps(
            t!("practice.pitch"),
            t!("practice.semitones", value = shown),
            &tokens,
            (
                "practice-lower",
                t!("practice.lower"),
                run(weak.clone(), |view| view.pitch(-1.0)),
            ),
            (
                "practice-higher",
                t!("practice.higher"),
                run(weak, |view| view.pitch(1.0)),
            ),
        );
        let mut marks = div()
            .key_context("Input mode=range")
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(self.mark_button(Mark::From, from, cx))
            .child(div().w(px(12.)).h(px(1.)).bg(tokens.ink_muted.opacity(0.55)))
            .child(self.mark_button(Mark::To, to, cx));
        if from.is_some() {
            marks = marks.child(
                icon_button("practice-clear", IconName::Close, t!("practice.clear"))
                    .sized(px(28.0), px(14.0))
                    .ghost()
                    .disabled(false)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.line = None;
                        view.set(None, None);
                        cx.notify();
                    })),
            );
        }
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_x(px(16.0))
            .gap_y(px(8.0))
            .child(marks)
            .child(speed)
            .child(pitch)
            .children(self.trim_menu(&slice));
        div()
            .id("practice-bar")
            .test_support()
            .w_full()
            .p(px(10.))
            .rounded(px(16.))
            .bg(tokens.surface_raised)
            .border_1()
            .border_color(tokens.ink.opacity(0.10))
            .text_color(tokens.ink)
            .child(row)
    }
}

/// `1:05.2`
fn moment(ms: u32) -> String {
    format!("{}:{:02}.{}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10)
}
