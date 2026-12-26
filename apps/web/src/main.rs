//! Trunk loads the same stable Wasm module in three isolated realms. The host calls
//! exactly one entry point in each realm, after acquiring the library lock on the page.

#[cfg(target_family = "wasm")]
mod bridge;
#[cfg(target_family = "wasm")]
mod controls;
#[cfg(target_family = "wasm")]
mod page;
#[cfg(all(target_family = "wasm", feature = "japanese"))]
mod readings;
#[cfg(target_family = "wasm")]
mod workers;

fn main() {
    #[cfg(target_family = "wasm")]
    gpui_kit::platform::web_init();
}
