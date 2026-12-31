//! Managing sources: folders on this computer, Navidrome / Subsonic, Jellyfin, and plugins.

mod form;
pub(crate) mod model;
mod view;

use au_contracts::nav::RouteKind;
use au_ui_kit::Registry;

pub use self::form::web_local_notice;
pub(crate) use self::form::{FormEvent, SourceForm};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Sources, |_route, ui, window, cx| {
        view::SourcesView::new(ui, window, cx).into()
    });
}
