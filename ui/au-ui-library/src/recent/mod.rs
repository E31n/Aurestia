//! Recently added, recently played and on this day.

mod page;
mod preview;

pub(crate) use preview::Preview;

use au_contracts::nav::RouteKind;
use au_ui_kit::Registry;

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Recent, page::open);
}
