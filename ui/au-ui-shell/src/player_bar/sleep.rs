//! The countdown only needs a clock while the speaker menu is open.

use std::time::Duration;

use au_contracts::engine::{Intent, PlayStatus, PlaybackIntent, SleepMode};
use au_ui_kit::controls::{ButtonVariants as _, PopupMenuItem, button};
use au_ui_kit::{Command, IconName, Registry, UiCx, follow, t};
use gpui_kit::component::{Icon, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Task, Window,
    div, px, text,
};

fn set(ui: &UiCx, mode: SleepMode) {
    ui.engine.dispatch(Intent::Playback(PlaybackIntent::Sleep { mode }));
}

fn choices() -> [(SleepMode, &'static str, Command); 7] {
    macro_rules! choice {
        ($mode:expr, $name:literal) => {
            (
                $mode,
                concat!("shell.timer-", $name),
                Command {
                    id: concat!("sleep-", $name),
                    title: concat!("shell.sleep-", $name),
                    section: "player",
                    keys: &[],
                    widgets: None,
                    run: |ui, _| set(ui, $mode),
                },
            )
        };
    }
    [
        choice!(SleepMode::After { minutes: 15 }, "15"),
        choice!(SleepMode::After { minutes: 30 }, "30"),
        choice!(SleepMode::After { minutes: 45 }, "45"),
        choice!(SleepMode::After { minutes: 60 }, "60"),
        choice!(SleepMode::EndOfTrack, "song"),
        choice!(SleepMode::EndOfQueue, "queue"),
        choice!(SleepMode::Off, "off"),
    ]
}

pub(super) fn register(reg: &mut Registry) {
    for (_, _, command) in choices() {
        reg.command(command);
    }
}

pub(super) fn item(ui: UiCx, cx: &mut App) -> PopupMenuItem {
    let label = countdown(&ui).0;
    let view = cx.new(|cx| {
        follow(&ui.engine.slices().playback, cx, |_: &mut Countdown, _, _| {});
        follow(&ui.engine.slices().queue, cx, |_, _, _| {});
        Countdown {
            ui: ui.clone(),
            tick: None,
        }
    });
    PopupMenuItem::element(move |_, _| view.clone())
        .icon(Icon::new(IconName::MoonSleep))
        .accessibility_label(label)
        .on_click(move |_, window, cx| {
            let ui = ui.clone();
            window.open_dialog(cx, move |dialog, _, _| {
                let ui = ui.clone();
                dialog
                    .title(t!("shell.sleep"))
                    .centered()
                    .w(px(300.0))
                    .content(move |content, _, _| {
                        let current = ui
                            .engine
                            .slices()
                            .playback
                            .borrow()
                            .sleep
                            .map_or(SleepMode::Off, |s| s.mode);
                        let mut list = content.flex().flex_col().gap_1();
                        for (index, (mode, label, _)) in choices().into_iter().enumerate() {
                            let ui = ui.clone();
                            list = list.child(
                                button(("sleep-mode", index), t!(label))
                                    .ghost()
                                    .w_full()
                                    .toggled(mode == current)
                                    .on_click(move |_, window, cx| {
                                        set(&ui, mode);
                                        window.close_dialog(cx);
                                    }),
                            );
                        }
                        list
                    })
            });
        })
}

struct Countdown {
    ui: UiCx,
    tick: Option<Task<()>>,
}

fn countdown(ui: &UiCx) -> (SharedString, Option<u64>) {
    let play = ui.engine.slices().playback.borrow();
    let Some(sleep) = play.sleep else {
        return (t!("shell.sleep"), None);
    };
    let now = ui.engine.mono_ms();
    let (left, ticking) = if let Some(end) = sleep.ends_at_mono_ms {
        (end.saturating_sub(now), true)
    } else if matches!(sleep.mode, SleepMode::EndOfTrack | SleepMode::EndOfQueue) {
        let end = play
            .track
            .as_ref()
            .and_then(|t| t.trim.end_ms)
            .unwrap_or(play.duration_ms);
        let mut remaining = u64::from(end.saturating_sub(play.position_at(now)));
        if sleep.mode == SleepMode::EndOfQueue {
            remaining = remaining.saturating_add(ui.engine.slices().queue.borrow().after_current_ms);
        }
        let speed = f64::from(play.dsp.speed).max(0.5);
        (
            (remaining as f64 / speed).ceil() as u64,
            play.status == PlayStatus::Playing,
        )
    } else {
        return (t!("shell.sleep"), None);
    };
    let seconds = left.div_ceil(1000);
    let time = format!("{}:{:02}", seconds / 60, seconds % 60);
    let wait = (ticking && left > 0).then(|| (left - 1) % 1000 + 1);
    (t!("shell.sleep-left", time = time), wait)
}

impl Render for Countdown {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, wait) = countdown(&self.ui);
        self.tick = wait.filter(|_| window.visibility().is_visible()).map(|ms| {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(Duration::from_millis(ms)).await;
                let _ = view.update(cx, |_, cx| cx.notify());
            })
        });
        div().child(text!(id = "sleep-countdown", label))
    }
}
