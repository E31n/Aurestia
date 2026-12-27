//! Prepare the offline lobby image without modifying the source PNG.
use std::{env, path::PathBuf, process::Command};

fn main() {
    let source = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join("../../assets/backgrounds/drawable-nodpi/lobby_default.png");
    println!("cargo:rerun-if-changed={}", source.display());

    // Use the original image for native packages and quick development builds.
    let backdrop = if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && env::var("PROFILE").as_deref() == Ok("release")
    {
        let webp = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("lobby_default.webp");
        let status = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-i"])
            .arg(&source)
            .args([
                "-frames:v",
                "1",
                "-c:v",
                "libwebp",
                "-compression_level",
                "6",
                "-quality",
                "92",
            ])
            .arg(&webp)
            .status()
            .expect("Web releases require ffmpeg with the libwebp encoder on PATH");
        assert!(status.success(), "FFmpeg could not encode the web lobby background");
        webp
    } else {
        source
    };
    println!("cargo:rustc-env=AURESTIA_BACKDROP={}", backdrop.display());
}
