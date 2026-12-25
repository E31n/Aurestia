//! One overlay for direct manipulation. A foreground element can claim a press before the stage.

use std::collections::HashMap;
use std::rc::Rc;

use au_ui_kit::{Registry, UiCx};
use gpui_kit::{AnyElement, App, Entity, Window};

use crate::{StageArea, TileBody};

pub fn register(_: &mut Registry) {}

/// Use `StageArea::hit` to select and `TileBody::at` with the existing entity for a preview.
pub fn overlay(
    _: Rc<StageArea>,
    _: &HashMap<String, Entity<TileBody>>,
    _: &UiCx,
    _: &mut Window,
    _: &mut App,
) -> Option<AnyElement> {
    None
}
