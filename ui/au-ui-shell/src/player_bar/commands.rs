//! Commands of the player strip that the palette and widgets can run.

use au_contracts::engine::{Intent, LibraryIntent, PlayTarget, PlaybackIntent};
use au_ui_kit::{Command, Registry, UiCx};
use gpui_kit::App;

/// Registers the player commands (`like-song`, `play-pause`, `next`, `previous`).
pub fn register(reg: &mut Registry) {
    reg.command(Command {
        id: "like-song",
        title: "shell.like-song",
        section: "player",
        keys: &["shift-l"],
        widgets: Some("library"),
        run: |ui: &UiCx, _: &mut App| {
            let change = {
                let slice = ui.engine.slices().playback.borrow();
                slice.track.as_ref().map(|track| (track.id, !track.state.liked))
            };
            if let Some((id, on)) = change {
                ui.engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
                    what: PlayTarget::Tracks(vec![id]),
                    on,
                }));
            }
        },
    });
    reg.command(Command {
        id: "play-pause",
        title: "shell.play-pause",
        section: "player",
        keys: &["space"],
        widgets: Some("app"),
        run: |ui: &UiCx, _: &mut App| {
            ui.engine.dispatch(Intent::Playback(PlaybackIntent::Toggle));
        },
    });
    reg.command(Command {
        id: "next",
        title: "shell.next",
        section: "player",
        keys: &["j"],
        widgets: Some("app"),
        run: |ui: &UiCx, _: &mut App| {
            ui.engine.dispatch(Intent::Playback(PlaybackIntent::Next));
        },
    });
    reg.command(Command {
        id: "previous",
        title: "shell.previous",
        section: "player",
        keys: &["k"],
        widgets: Some("app"),
        run: |ui: &UiCx, _: &mut App| {
            ui.engine.dispatch(Intent::Playback(PlaybackIntent::Previous));
        },
    });
}
