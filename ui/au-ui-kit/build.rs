//! Collects the texts of all screens and of the engine's notices, so that a new module only adds a file of its own.
//!
//! `ui/<crate>/i18n/en/<module>.ftl`, the same of the desktop app, and `crates/au-engine/src/**/<module>/notices.en.ftl` both belong to `<module>`.
//!
//! And makes a name in Rust for every icon in `icons/`.

use std::collections::BTreeMap;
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
    // Seen from this crate. Checkouts that share a build folder must not read each other's files, so nothing written
    // down here names the folder of a checkout.
    let from_here = |path: &Path| -> Result<String, Box<dyn Error>> {
        let below = path.strip_prefix(&root)?.to_str().ok_or("a name that is no text")?;
        Ok(format!("../../{}", below.replace('\\', "/")))
    };
    let mut texts = Vec::new();
    for krate in folders(&root.join("ui"))?
        .into_iter()
        .chain([root.join("apps").join("desktop")])
    {
        let texts_of_crate = krate.join("i18n").join("en");
        // Cargo takes a folder that does not exist for one that changes all the time.
        if texts_of_crate.is_dir() {
            println!("cargo::rerun-if-changed={}", from_here(&texts_of_crate)?);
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
        let file = from_here(file)?;
        println!("cargo::rerun-if-changed={file}");
        code += &format!("    ({module:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{file}\"))),\n");
    }
    code += "];\n";
    let out = PathBuf::from(env::var("OUT_DIR")?);
    fs::write(out.join("texts.rs"), code)?;
    icons(&here.join("icons"), &out)
}

/// One file with all of them, sorted by name, and where in it each one begins.
fn icons(folder: &Path, out: &Path) -> Result<(), Box<dyn Error>> {
    let mut found = BTreeMap::new();
    for file in ["solar.txt", "own.txt"] {
        println!("cargo::rerun-if-changed=icons/{file}");
        for line in fs::read_to_string(folder.join(file))?
            .lines()
            .filter(|line| !line.starts_with('#'))
        {
            let (name, body) = line.split_once(' ').ok_or("a line without a picture")?;
            if found.insert(name.to_owned(), body.to_owned()).is_some() {
                return Err(format!("the icon `{name}` is there twice").into());
            }
        }
    }
    let (mut variants, mut names, mut ends, mut all) = (String::new(), String::new(), String::new(), String::new());
    for (name, body) in &found {
        all += body;
        variants += &format!("    {},\n", in_rust(name));
        names += &format!("    {name:?},\n");
        ends += &format!("    {},\n", all.len());
    }
    let count = found.len();
    let list: String = found
        .keys()
        .map(|name| format!("    IconName::{},\n", in_rust(name)))
        .collect();
    fs::write(out.join("icons.txt"), all)?;
    fs::write(
        out.join("icons.rs"),
        format!(
            "/// Every icon there is. [`IconName::name`] is what a layout calls it.\n\
             #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]\n#[repr(u16)]\n\
             pub enum IconName {{\n{variants}}}\n\
             static ALL: [IconName; {count}] = [\n{list}];\n\
             static NAMES: [&str; {count}] = [\n{names}];\n\
             static ENDS: [usize; {count}] = [\n{ends}];\n\
             static PICTURES: &str = include_str!(concat!(env!(\"OUT_DIR\"), \"/icons.txt\"));\n"
        ),
    )?;
    Ok(())
}

/// `music-note-2` is `MusicNote2`.
fn in_rust(name: &str) -> String {
    name.split('-')
        .map(|part| {
            let mut letters = part.chars();
            letters
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + letters.as_str())
                .unwrap_or_default()
        })
        .collect()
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
