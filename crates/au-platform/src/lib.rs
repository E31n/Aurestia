//! Everything that differs between systems and browsers.

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod alert;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod awake;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod battery;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod discord;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod hotkeys;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod instance;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod ipc;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod media_controls;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod network;
#[cfg(not(target_family = "wasm"))]
pub mod paths;
#[cfg(not(target_family = "wasm"))]
pub mod plugins;
#[cfg(not(target_family = "wasm"))]
pub mod runtime;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod secrets;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod tray;
#[cfg(target_family = "wasm")]
pub mod web;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod zoom;
