//! Jellyfin against invented API replies.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod connect;
mod likes;
mod lyrics;
mod play;
mod playlists;
mod report;
mod scan;
mod similar;
mod support;
