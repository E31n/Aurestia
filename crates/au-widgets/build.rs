//! Packs every folder of `assets/widgets/` into the program.

#[path = "src/builtin/pack.rs"]
mod pack;

use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../../assets");
    println!("cargo:rerun-if-changed=../../assets/widgets");
    let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        panic!("CARGO_MANIFEST_DIR is not set");
    };
    let crate_dir = PathBuf::from(manifest_dir);
    let assets = crate_dir.join("../../assets/widgets");
    let widgets = match pack::scan(&assets) {
        Ok(widgets) => widgets,
        Err(error) => panic!("could not read assets/widgets: {error}"),
    };
    for widget in &widgets {
        println!("cargo:rerun-if-changed=../../assets/widgets/{}", widget.id);
        for file in &widget.files {
            println!(
                "cargo:rerun-if-changed=../../assets/widgets/{}/{}",
                widget.id, file.path
            );
        }
    }
    let generated = pack::render(&widgets, "../../assets/widgets");
    let Some(out_dir) = std::env::var_os("OUT_DIR") else {
        panic!("OUT_DIR is not set");
    };
    let out = PathBuf::from(out_dir).join("builtins.rs");
    if let Err(error) = fs::write(&out, generated) {
        panic!("could not write builtins.rs: {error}");
    }
}
