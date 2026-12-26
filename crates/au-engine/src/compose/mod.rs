//! Builds the engine for each platform. The only code that knows every crate.

#[cfg(not(target_family = "wasm"))]
pub mod android;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod desktop;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod plugins;
#[cfg(not(target_family = "wasm"))]
#[cfg_attr(target_os = "android", allow(dead_code))] // Desktop streams use Sound, Android supplies Media3.
mod providers;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod readings;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod script;
#[cfg(target_family = "wasm")]
pub mod web;
