//! The lyrics, queue and visualiser areas: pages that are put into a layout when somebody offers one for their route.

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{Registry, UiCx};
use gpui_kit::{AnyView, App, Context, Window};

use super::NowPlaying;
use super::layout::Layout;

#[derive(Default)]
pub(super) struct Slots {
    lyrics: Slot,
    queue: Slot,
    stage: Slot,
}

#[derive(Default)]
struct Slot {
    view: Option<AnyView>,
    looked: bool,
}

impl Slots {
    fn for_kind(&mut self, kind: RouteKind) -> &mut Slot {
        match kind {
            RouteKind::Queue => &mut self.queue,
            RouteKind::Visualizer => &mut self.stage,
            _ => &mut self.lyrics,
        }
    }
}

impl NowPlaying {
    /// The view of the layout's slot, made once, if somebody offers one for its route.
    pub(super) fn slot(&mut self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyView> {
        let kind = match layout {
            Layout::Lyrics => RouteKind::Lyrics,
            Layout::Queue => RouteKind::Queue,
            Layout::Stage => RouteKind::Visualizer,
            _ => return None,
        };
        let slot = self.slots.for_kind(kind);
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
