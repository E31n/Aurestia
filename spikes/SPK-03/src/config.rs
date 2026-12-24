//! Deserialization and build-time compilation must agree on these settings.
pub fn options(policy: &str) -> wasmtime::Config {
    let mut options = wasmtime::Config::new();
    options
        .epoch_interruption(policy != "fuel")
        .consume_fuel(policy != "epoch")
        .max_wasm_stack(512 << 10)
        .wasm_multi_memory(false)
        .memory_reservation(16 << 20)
        .memory_reservation_for_growth(0)
        .memory_guard_size(64 << 10);
    options
}
