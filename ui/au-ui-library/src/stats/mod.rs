//! Statistics.

mod heatmap;
pub(crate) mod lists;
mod page;
mod share;
pub(crate) mod time;

use au_contracts::nav::RouteKind;
use au_ui_kit::Registry;

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Stats, page::open);
}
