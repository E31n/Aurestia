//! Builds the engine for each platform. The only code that knows every crate.

#[cfg(not(target_family = "wasm"))]
pub mod android;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod desktop;
// The web and Android take their servers from here too, once APP-02 and AND-02 put them together.
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod plugins;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod providers;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod readings;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod script;
#[cfg(target_family = "wasm")]
pub mod web;
