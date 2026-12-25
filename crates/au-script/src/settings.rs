//! The build and the app must agree on all of this.

/// The most a script can ever have, as in `tools/script-guest.ps1`.
pub const MOST_MEMORY: usize = 64 << 20;

pub fn config() -> wasmtime::Config {
    let mut config = wasmtime::Config::new();
    config
        .epoch_interruption(true)
        .consume_fuel(true)
        .max_wasm_stack(512 << 10)
        .wasm_multi_memory(false)
        .memory_reservation(MOST_MEMORY as u64)
        .memory_reservation_for_growth(0)
        .memory_guard_size(64 << 10);
    config
}
