//! Songs, albums, playlists, search and what belongs to them.

pub mod albums;
pub mod artists;
mod detail;
pub mod downloads;
pub mod folders;
pub mod mixes;
mod page;
pub mod playlists;
pub mod recent;
pub mod search;
pub mod smart;
pub mod stats;
pub mod tracks;
pub mod versions;

use au_ui_kit::Registry;

/// Tells the app what is in this crate. A new screen fills the `register` of its own module.
pub fn register(reg: &mut Registry) {
    albums::register(reg);
    artists::register(reg);
    downloads::register(reg);
    folders::register(reg);
    mixes::register(reg);
    playlists::register(reg);
    recent::register(reg);
    search::register(reg);
    smart::register(reg);
    stats::register(reg);
    tracks::register(reg);
    versions::register(reg);
}
