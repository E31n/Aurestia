//! Now Playing side panels are created lazily. Closing the visualiser drops its timers.

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{Registry, UiCx};
use gpui_kit::{AnyView, App, Context, Window};

use super::NowPlaying;
use super::layout::Panel;

#[derive(Default)]
pub(super) struct Slots {
    visualizer: Slot,
    lyrics: Slot,
    queue: Slot,
}

#[derive(Default)]
struct Slot {
    view: Option<AnyView>,
    looked: bool,
}

impl Slots {
    pub(super) fn visualizer_handles_key(&self, key: &str, window: &Window, cx: &App) -> bool {
        self.visualizer
            .view
            .as_ref()
            .is_some_and(|view| crate::visualizer::handles_key(view, key, window, cx))
    }

    pub(super) fn close_visualizer(&mut self, window: &Window, cx: &App) {
        if let Some(view) = std::mem::take(&mut self.visualizer).view {
            crate::visualizer::close_panel(view, window, cx);
        }
    }

    fn for_panel(&mut self, panel: Panel) -> Option<&mut Slot> {
        match panel {
            Panel::Visualizer => Some(&mut self.visualizer),
            Panel::Lyrics => Some(&mut self.lyrics),
            Panel::Queue => Some(&mut self.queue),
            Panel::None => None,
        }
    }
}

impl NowPlaying {
    /// The view of the open side panel, created once if registered for its route.
    pub(super) fn slot(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyView> {
        if panel != Panel::Visualizer {
            self.slots.close_visualizer(window, cx);
        }
        let kind = match panel {
            Panel::Visualizer => RouteKind::Visualizer,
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
    if !cx.has_global::<Registry>() || !Registry::get(cx).has_view(kind) {
        return None;
    }
    Some(match kind {
        RouteKind::Visualizer => crate::visualizer::embedded(ui.clone(), window, cx),
        _ => Registry::open(route(kind), ui, window, cx),
    })
}
