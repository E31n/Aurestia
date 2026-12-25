//! Scans `assets/widgets/` and renders the embedded built-in table.
//!
//! Included by `build.rs` and by the install test, so not part of the library (the browser has no files).

use std::fs;
use std::io;
use std::path::Path;

pub struct ScannedFile {
    pub path: String,
}

pub struct ScannedWidget {
    pub id: String,
    pub files: Vec<ScannedFile>,
}

/// Every folder under `assets`, sorted by folder name, with every file under it sorted by relative path.
pub fn scan(assets: &Path) -> io::Result<Vec<ScannedWidget>> {
    let read = match fs::read_dir(assets) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut folders = Vec::new();
    for entry in read {
        let path = entry?.path();
        if path.is_dir() {
            folders.push(path);
        }
    }
    folders.sort();
    let mut widgets = Vec::new();
    for folder in folders {
        let Some(id) = folder
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.to_string())
        else {
            return Err(io::Error::other("a widget folder name is not UTF-8"));
        };
        let mut files = Vec::new();
        collect(&folder, &folder, &mut files)?;
        files.sort_by(|a, b| a.path.cmp(&b.path));
        widgets.push(ScannedWidget { id, files });
    }
    Ok(widgets)
}

fn collect(root: &Path, folder: &Path, out: &mut Vec<ScannedFile>) -> io::Result<()> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder)? {
        paths.push(entry?.path());
    }
    paths.sort();
    for path in paths {
        let metadata = fs::metadata(&path)?;
        if metadata.is_dir() {
            collect(root, &path, out)?;
        } else if metadata.is_file() {
            let relative = path
                .strip_prefix(root)
                .map_err(|_| io::Error::other("a widget file is outside its folder"))?;
            let mut parts = Vec::new();
            for part in relative.components() {
                let Some(text) = part.as_os_str().to_str() else {
                    return Err(io::Error::other("a widget file name is not UTF-8"));
                };
                parts.push(text);
            }
            out.push(ScannedFile {
                path: parts.join("/"),
            });
        }
    }
    Ok(())
}

/// Renders the `BUILTINS` static, including each file relative to the crate directory with `prefix`.
pub fn render(widgets: &[ScannedWidget], prefix: &str) -> String {
    let mut text = String::from("pub static BUILTINS: &[Builtin] = &[\n");
    for widget in widgets {
        text.push_str(&format!(
            "    Builtin {{\n        id: {:?},\n        files: &[\n",
            widget.id
        ));
        for file in &widget.files {
            let include = format!("{prefix}/{}/{}", widget.id, file.path);
            text.push_str("            BuiltinFile { path: ");
            text.push_str(&format!("{:?}", file.path));
            text.push_str(", bytes: include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/\", ");
            text.push_str(&format!("{:?}", include));
            text.push_str(")) },\n");
        }
        text.push_str("        ],\n    },\n");
    }
    text.push_str("];\n");
    text
}
