//! One overlay for direct manipulation. A foreground element can claim a press before the stage.

use std::rc::Rc;

use au_ui_kit::{Registry, UiCx};
use gpui_kit::{AnyElement, App, Window};

use crate::StageArea;

pub fn register(_: &mut Registry) {}

pub fn overlay(_: Rc<StageArea>, _: &UiCx, _: &mut Window, _: &mut App) -> Option<AnyElement> {
    None
}
