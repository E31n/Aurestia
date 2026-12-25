//! Jellyfin against invented API replies.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod connect;
mod play;
mod scan;
mod support;
