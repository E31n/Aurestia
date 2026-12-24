//! The database: schema, repositories, search.

pub mod db;
#[cfg(target_family = "wasm")]
pub mod db_web;
pub mod library;
pub mod media;
pub mod outbox;
pub mod playlists;
pub mod queues;
pub mod search;
pub mod settings;
pub mod smart;
pub mod sources;
pub mod state;
