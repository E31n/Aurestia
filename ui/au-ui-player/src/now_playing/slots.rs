//! The lyrics, queue and visualiser areas: pages that are put into a layout when somebody offers one for their route.

use std::any::TypeId;
use std::sync::OnceLock;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{AnyView, Registry, UiCx};
use gpui_kit::{App, Context, Window};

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

/// `Registry` has no way to ask whether a route has a view. The view of a route it does not have comes from a
/// `Registry` with no views at all, so that type is found once and compared with what `open` gave back.
fn open(kind: RouteKind, ui: &UiCx, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    if !cx.has_global::<Registry>() {
        return None;
    }
    let view = Registry::open(route(kind), ui, window, cx);
    if view.entity_type() == not_here(ui, window, cx) {
        None
    } else {
        Some(view)
    }
}

fn not_here(ui: &UiCx, window: &mut Window, cx: &mut App) -> TypeId {
    static NOT_HERE: OnceLock<TypeId> = OnceLock::new();
    *NOT_HERE.get_or_init(|| {
        let real = cx.remove_global::<Registry>();
        cx.set_global(Registry::default());
        let probe = Registry::open(route(RouteKind::Player), ui, window, cx);
        cx.set_global(real);
        probe.entity_type()
    })
}
