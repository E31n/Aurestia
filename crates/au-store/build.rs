//! Lists `migrations/NNNN_name.sql` for `src/db/migrate.rs`, so that a new file is all a new migration needs.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=migrations");
    let mut found = BTreeMap::new();
    for entry in fs::read_dir("migrations")? {
        let path = entry?.path();
        let (number, name) = name_of(&path).ok_or_else(|| format!("{} is not called NNNN_name.sql", path.display()))?;
        if let Some((other, _)) = found.insert(number, (name.clone(), path)) {
            return Err(format!("`{name}` and `{other}` both have the number {number:04}").into());
        }
    }
    let list: String = found
        .into_iter()
        .map(|(version, (name, _))| {
            // The path is worked out by the compiler: checkouts that share a build folder must not read each other's files.
            let file = format!("/migrations/{version:04}_{name}.sql");
            let sql = format!("include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {file:?}))");
            format!("    Migration {{ version: {version}, name: {name:?}, sql: {sql} }},\n")
        })
        .collect();
    let to = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR")?).join("migrations.rs");
    Ok(fs::write(to, format!("&[\n{list}]"))?)
}

fn name_of(path: &Path) -> Option<(u32, String)> {
    let (number, name) = path.file_name()?.to_str()?.strip_suffix(".sql")?.split_once('_')?;
    let number = (number.len() == 4).then(|| number.parse().ok())??;
    Some((number, name.to_owned()))
}
