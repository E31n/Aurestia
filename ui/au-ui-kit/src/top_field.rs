//! One search box for the window: the field of the open page stands in the title bar, in the place of the search there.
//!
//! The page keeps the text and everything that happens with it. A frame without room for the field leaves it to the page.

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, Global, SharedString, WeakEntity};

#[derive(Default)]
struct Top {
    /// The frame shows the field of the page.
    hosts: bool,
    field: Option<(WeakEntity<InputState>, SharedString)>,
}

impl Global for Top {}

/// By a page that is made for typing into this field. `label` is for a screen reader.
pub fn offer(field: &Entity<InputState>, label: SharedString, cx: &mut App) {
    cx.default_global::<Top>().field = Some((field.downgrade(), label));
}

/// By the frame, before it draws the page: whether it has room for the field.
pub fn host(hosts: bool, cx: &mut App) {
    if hosted(cx) != hosts {
        cx.default_global::<Top>().hosts = hosts;
    }
}

/// Whether the frame shows the field, so that the page does not.
pub fn hosted(cx: &App) -> bool {
    cx.try_global::<Top>().is_some_and(|top| top.hosts)
}

/// What the last page has offered, as long as it is there.
pub fn offered(cx: &App) -> Option<(Entity<InputState>, SharedString)> {
    let (field, label) = cx.try_global::<Top>()?.field.as_ref()?;
    Some((field.upgrade()?, label.clone()))
}
