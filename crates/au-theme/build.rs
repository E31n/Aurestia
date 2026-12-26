//! Generate a stable list of file references, including nested assets for wasm.

use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-env-changed=AURESTIA_THEME_BUNDLE");
    let compact = match env::var("AURESTIA_THEME_BUNDLE").as_deref() {
        Err(_) | Ok("full") => false,
        Ok("signal") if env::var("CARGO_CFG_TARGET_FAMILY").as_deref() != Ok("wasm") => true,
        _ => return Err(io::Error::other("expected full or signal (desktop only)")),
    };
    let root = Path::new("../../assets/skins");
    // Watching only the files we found would miss a newly installed skin.
    writeln!(io::stdout(), "cargo:rerun-if-changed={}", root.display())?;
    let output = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing build output directory"))?;
    let out = PathBuf::from(output);
    let mut index = fs::File::create(out.join("skins.rs"))?;
    let mut catalog = fs::File::create(out.join("optional.rs"))?;
    writeln!(index, "vec![")?;
    writeln!(catalog, "&[")?;
    for entry in entries(root)? {
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let dir = entry.path();
        let folder = entry.file_name();
        let name = utf8(Path::new(&folder))?;
        let mut files = Vec::new();
        collect(&dir, &dir, &mut files)?;
        if !files.iter().any(|file| file == "skin.json") {
            return Err(io::Error::other(format!("{name} has no skin.json")));
        }
        if compact && name != "signal" {
            writeln!(catalog, "Spec {{ folder: {name:?}, files: &[")?;
            for file in files {
                let bytes = fs::read(dir.join(&file))?;
                let hash: [u8; 32] = Sha256::digest(&bytes).into();
                writeln!(catalog, "({file:?}, {}, {hash:?}),", bytes.len())?;
            }
            writeln!(catalog, "] }},")?;
            continue;
        }
        writeln!(index, "PackedSkin {{ folder: {name:?}, files: Files::Embedded(&[")?;
        for file in files {
            let relative = format!("/../../assets/skins/{name}/{file}");
            writeln!(
                index,
                "({file:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {relative:?}))),"
            )?;
        }
        writeln!(index, "]) }},")?;
    }
    // Two alternate layouts use Signal's materials. They only need a layout file.
    if compact {
        for name in ["night", "shelf"] {
            let path = format!("../../assets/presets/{name}.json");
            println!("cargo:rerun-if-changed={path}");
            let bytes = fs::read(path)?;
            let hash: [u8; 32] = Sha256::digest(&bytes).into();
            writeln!(
                catalog,
                "Spec {{ folder: {name:?}, files: &[(\"preset.json\", {}, {hash:?})] }},",
                bytes.len()
            )?;
        }
    }
    writeln!(catalog, "]")?;
    writeln!(index, "]")
}

fn entries(dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    Ok(entries)
}

fn utf8(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| io::Error::other("skin paths must be UTF-8"))
}

fn collect(root: &Path, dir: &Path, files: &mut Vec<String>) -> io::Result<()> {
    for entry in entries(dir)? {
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect(root, &path, files)?;
        } else if kind.is_file() {
            let relative = path.strip_prefix(root).map_err(io::Error::other)?;
            files.push(utf8(relative)?.replace('\\', "/"));
        } else {
            return Err(io::Error::other(
                "a packed skin must contain only files and directories",
            ));
        }
    }
    Ok(())
}
