//! Builds the engine for each platform. The only code that knows every crate.

#[cfg(not(target_family = "wasm"))]
pub mod android;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod desktop;
mod providers;
#[cfg(target_family = "wasm")]
pub mod web;
