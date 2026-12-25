//! Compiles `guest.wasm` for the target, so that the app has no compiler in it.

use std::path::PathBuf;
use std::{env, fs, thread};

#[path = "src/settings.rs"]
mod settings;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=guest.wasm");
    println!("cargo::rerun-if-changed=src/settings.rs");
    println!("cargo::rerun-if-changed=build.rs");
    let target = env::var("TARGET")?;
    if target.starts_with("wasm32") {
        return Ok(());
    }
    let out = PathBuf::from(env::var("OUT_DIR")?).join("guest.cwasm");
    let compile = move || -> Result<(), String> {
        let bytes = fs::read("guest.wasm").map_err(|error| error.to_string())?;
        let mut config = settings::config();
        // Naming the target keeps out what only the processor of this computer can do.
        config.target(&target).map_err(|error| format!("{error:?}"))?;
        let engine = wasmtime::Engine::new(&config).map_err(|error| format!("{error:?}"))?;
        let module = engine.precompile_module(&bytes).map_err(|error| format!("{error:?}"))?;
        fs::write(out, module).map_err(|error| error.to_string())
    };
    // Without optimisation the compiler needs more than the 1 MiB that Windows gives the first thread.
    let done = thread::Builder::new().stack_size(16 << 20).spawn(compile)?.join();
    done.map_err(|_| "the compiler has crashed")??;
    Ok(())
}
