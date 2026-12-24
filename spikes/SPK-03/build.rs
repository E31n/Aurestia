#[cfg(not(any(feature = "epoch", feature = "fuel", feature = "both")))]
fn main() {}

#[cfg(any(feature = "epoch", feature = "fuel", feature = "both"))]
#[path = "src/config.rs"]
mod config;

#[cfg(any(feature = "epoch", feature = "fuel", feature = "both"))]
fn main() -> wasmtime::Result<()> {
    use std::{env, fs, io::Write, path::PathBuf, process::Command};

    let target = env::var("TARGET")?;
    if target.starts_with("wasm32") {
        return Ok(());
    }
    for file in [
        "build.rs",
        "guest.ps1",
        "Cargo.lock",
        "Cargo.toml",
        "src/config.rs",
        "src/lib.rs",
        "src/status.rs",
        "src/frame.rs",
        "src/quick.rs",
        "cases.tsv",
        "harden.js",
        "probe.js",
        "next.js",
    ] {
        writeln!(std::io::stdout(), "cargo:rerun-if-changed={file}")?;
    }
    for key in [
        "ANDROID_NDK_HOME",
        "CC_wasm32_unknown_unknown",
        "AR_wasm32_unknown_unknown",
    ] {
        writeln!(std::io::stdout(), "cargo:rerun-if-env-changed={key}")?;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| wasmtime::format_err!("no OUT_DIR"))?);
    // Stable Cargo has no artifact dependencies. The guest uses the shared
    // target root but a distinct profile, so the inner build cannot wait for
    // the outer build's profile lock. Never propagate host or Android flags.
    struct Runtime;
    impl Runtime {
        fn guest(out: &std::path::Path) -> std::io::Result<bool> {
            let mut cmd = Command::new(if cfg!(windows) { "powershell.exe" } else { "pwsh" });
            cmd.args(["-NoProfile", "-File", "guest.ps1"]).arg(out);
            for key in [
                "CARGO_MAKEFLAGS",
                "MAKEFLAGS",
                "MFLAGS",
                "CARGO_ENCODED_RUSTFLAGS",
                "RUSTFLAGS",
            ] {
                cmd.env_remove(key);
            }
            // A lint invocation still needs the ordinary guest artifact. Let
            // Cargo lint the outer crate without replacing the inner compiler.
            if env::var_os("RUSTC_WORKSPACE_WRAPPER")
                .map(PathBuf::from)
                .as_deref()
                .and_then(std::path::Path::file_stem)
                .is_some_and(|name| name == "clippy-driver")
            {
                cmd.env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("CLIPPY_ARGS");
            }
            Ok(cmd.status()?.success())
        }

        fn compile(target: String, out: PathBuf) -> wasmtime::Result<()> {
            // Unoptimized Cranelift exceeds the Windows main thread's 1 MiB.
            std::thread::Builder::new()
                .stack_size(16 << 20)
                .spawn(move || {
                    let bytes = fs::read(out.join("guest.wasm"))?;
                    wasmtime::ensure!(
                        cranelift_codegen::isa::lookup_by_name(&target).is_ok(),
                        "unsupported target {target}"
                    );
                    for (policy, enabled) in [
                        ("epoch", cfg!(feature = "epoch")),
                        ("fuel", cfg!(feature = "fuel")),
                        ("both", cfg!(feature = "both")),
                    ] {
                        if enabled {
                            // Explicit targets suppress build-host CPU feature detection.
                            let mut options = config::options(policy);
                            options.target(&target)?;
                            let engine = wasmtime::Engine::new(&options)?;
                            fs::write(out.join(format!("{policy}.cwasm")), engine.precompile_module(&bytes)?)?;
                        }
                    }
                    Ok(())
                })?
                .join()
                .map_err(|_| wasmtime::format_err!("precompiler panicked"))?
        }
    }
    wasmtime::ensure!(Runtime::guest(&out)?, "failed to build the browser guest");
    Runtime::compile(target, out)
}
