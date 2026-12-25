//! Bookmarks across your songs.

mod page;
mod rows;

use au_contracts::nav::RouteKind;
use au_ui_kit::Registry;

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Bookmarks, page::open);
}
