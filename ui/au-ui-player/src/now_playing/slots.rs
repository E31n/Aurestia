//! The lyrics and queue side panel views, opened lazily from the Registry.

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{Registry, UiCx};
use gpui_kit::{AnyView, App, Context, Window};

use super::NowPlaying;
use super::layout::Panel;

#[derive(Default)]
pub(super) struct Slots {
    lyrics: Slot,
    queue: Slot,
}

#[derive(Default)]
struct Slot {
    view: Option<AnyView>,
    looked: bool,
}

impl Slots {
    // A hidden lyrics view would otherwise retain a practice loop and its shortcuts.
    pub(super) fn close_lyrics(&mut self) {
        self.lyrics = Slot::default();
    }

    fn for_panel(&mut self, panel: Panel) -> Option<&mut Slot> {
        match panel {
            Panel::Lyrics => Some(&mut self.lyrics),
            Panel::Queue => Some(&mut self.queue),
            Panel::None => None,
        }
    }
}

impl NowPlaying {
    /// The view of the open side panel, created once if registered for its route.
    pub(super) fn slot(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyView> {
        let kind = match panel {
            Panel::Lyrics => RouteKind::Lyrics,
            Panel::Queue => RouteKind::Queue,
            Panel::None => return None,
        };
        let slot = self.slots.for_panel(panel)?;
        if !slot.looked {
            slot.looked = true;
            slot.view = open(kind, &self.ui, window, cx);
        }
        slot.view.clone()
    }
}

fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

fn open(kind: RouteKind, ui: &UiCx, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    (cx.has_global::<Registry>() && Registry::get(cx).has_view(kind))
        .then(|| Registry::open(route(kind), ui, window, cx))
}
