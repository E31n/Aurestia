//! Collects the texts of all screens and of the engine's notices, so that a new module only adds a file of its own.
//!
//! `ui/<crate>/i18n/en/<module>.ftl` and `crates/au-engine/src/**/<module>/notices.en.ftl` both belong to `<module>`.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let here = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let root = here
        .ancestors()
        .nth(2)
        .ok_or("this crate lies in ui/au-ui-kit")?
        .to_path_buf();
    let mut texts = Vec::new();
    for krate in folders(&root.join("ui"))? {
        let texts_of_crate = krate.join("i18n").join("en");
        // Cargo takes a folder that does not exist for one that changes all the time.
        if texts_of_crate.is_dir() {
            println!("cargo::rerun-if-changed={}", texts_of_crate.display());
        }
        for file in files(&texts_of_crate)? {
            if file.extension().is_some_and(|kind| kind == "ftl") {
                let module = file
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .ok_or("a name that is no text")?;
                texts.push((module.to_owned(), file.clone()));
            }
        }
    }
    // Not the whole folder of the engine: every change there would build all screens again. A new file is seen with the
    // next change of this crate, and always in a fresh build.
    notices(&root.join("crates").join("au-engine").join("src"), &mut texts)?;
    texts.sort();

    let mut code = String::from("pub(super) static TEXTS: &[(&str, &str)] = &[\n");
    for (module, file) in &texts {
        println!("cargo::rerun-if-changed={}", file.display());
        code += &format!("    ({module:?}, include_str!({:?})),\n", file.display().to_string());
    }
    code += "];\n";
    fs::write(Path::new(&env::var("OUT_DIR")?).join("texts.rs"), code)?;
    Ok(())
}

fn notices(folder: &Path, texts: &mut Vec<(String, PathBuf)>) -> Result<(), Box<dyn Error>> {
    let file = folder.join("notices.en.ftl");
    if file.is_file() {
        let module = folder
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("a name that is no text")?;
        texts.push((module.to_owned(), file));
    }
    for inner in folders(folder)? {
        notices(&inner, texts)?;
    }
    Ok(())
}

fn folders(of: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    Ok(entries(of)?.into_iter().filter(|path| path.is_dir()).collect())
}

fn files(of: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    Ok(entries(of)?.into_iter().filter(|path| path.is_file()).collect())
}

fn entries(of: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    if !of.is_dir() {
        return Ok(Vec::new());
    }
    fs::read_dir(of)?.map(|entry| Ok(entry?.path())).collect()
}
