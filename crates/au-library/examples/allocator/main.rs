//! Native allocator comparison. Run through tools/allocator.py.
#[cfg(not(target_family = "wasm"))]
mod workload;

#[cfg(all(feature = "bench-mimalloc", not(target_family = "wasm")))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(not(target_family = "wasm"))]
#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let report = workload::run().await?;
    serde_json::to_writer(std::io::stdout(), &report)?;
    Ok(())
}

#[cfg(target_family = "wasm")]
fn main() {
    panic!("The allocator comparison requires native threads");
}
