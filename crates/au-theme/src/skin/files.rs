//! Both sources use the same reader. Packed skins never consult the host filesystem.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use super::{Opened, Skin, SkinProblem, problem, read, variant_name};

/// A folder embedded at compile time, including fonts, textures, icons and sounds.
pub struct PackedSkin {
    pub folder: &'static str,
    files: &'static [(&'static str, &'static [u8])],
}

impl PackedSkin {
    pub fn file(&self, name: &str) -> Option<&'static [u8]> {
        self.files
            .iter()
            .find(|(path, _)| *path == name)
            .map(|(_, bytes)| *bytes)
    }

    pub fn open(&self) -> Result<Opened, Vec<SkinProblem>> {
        let bytes = self
            .file("skin.json")
            .ok_or_else(|| vec![problem("skin.json", "missing document")])?;
        let mut opened = read(document(bytes)?, |name| Ok(self.file(name).is_some()))?;
        opened.copy_on_edit = true;
        Ok(opened)
    }
}

pub fn packed_skins() -> &'static [PackedSkin] {
    include!(concat!(env!("OUT_DIR"), "/skins.rs"))
}

/// Report mistakes in bundled data rather than silently shipping a different look.
pub fn builtin_skins() -> Result<Vec<Skin>, Vec<SkinProblem>> {
    let (skins, problems) = readable_skins();
    if problems.is_empty() { Ok(skins) } else { Err(problems) }
}

/// Every bundled skin that opens, and what is wrong with the bundle. One bad skin must not cost a person the others.
pub fn readable_skins() -> (Vec<Skin>, Vec<SkinProblem>) {
    let mut skins = Vec::new();
    let mut problems = Vec::new();
    for folder in packed_skins() {
        let errors = match folder.open() {
            Ok(opened) => {
                skins.push(opened.skin);
                opened.notes
            }
            Err(errors) => errors,
        };
        for mut error in errors {
            error.path = format!("{}/skin.json:{}", folder.folder, error.path);
            problems.push(error);
        }
    }
    (skins, problems)
}

/// File operations on the contract type. Editors should use [SkinIo::load_with_notes].
pub trait SkinIo: Sized {
    fn load(dir: impl AsRef<Path>) -> Result<Self, Vec<SkinProblem>>;
    fn load_with_notes(dir: impl AsRef<Path>) -> Result<Opened, Vec<SkinProblem>>;
    /// Write the document only. The directory owns any accompanying assets.
    fn save(&self, dir: impl AsRef<Path>) -> Result<(), Vec<SkinProblem>>;
}

fn document(bytes: &[u8]) -> Result<serde_json::Value, Vec<SkinProblem>> {
    serde_json::from_slice(bytes).map_err(|error| vec![problem("skin.json", error.to_string())])
}

fn io_problem(error: io::Error) -> Vec<SkinProblem> {
    vec![problem("skin.json", error.kind().to_string())]
}

impl SkinIo for Skin {
    fn load(dir: impl AsRef<Path>) -> Result<Self, Vec<SkinProblem>> {
        Self::load_with_notes(dir).map(|opened| opened.skin)
    }

    fn load_with_notes(dir: impl AsRef<Path>) -> Result<Opened, Vec<SkinProblem>> {
        let dir = dir.as_ref();
        if !available(dir, "skin.json").map_err(io_problem)? {
            return Err(vec![problem("skin.json", "missing document")]);
        }
        let bytes = fs::read(dir.join("skin.json")).map_err(io_problem)?;
        read(document(&bytes)?, |name| available(dir, name))
    }

    fn save(&self, dir: impl AsRef<Path>) -> Result<(), Vec<SkinProblem>> {
        let dir = dir.as_ref();
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| vec![problem("skin.json", error.to_string())])?;
        let opened = read(document(&bytes)?, |name| available(dir, name))?;
        if !opened.notes.is_empty() {
            return Err(opened.notes);
        }
        fs::create_dir_all(dir).map_err(io_problem)?;
        if available(dir, "skin.json").map_err(io_problem)? && Self::load_with_notes(dir)?.copy_on_edit {
            return Err(vec![problem("skin.json", "save a copy in a new folder")]);
        }
        // A new file also avoids following a pre-existing hard link on write.
        let staging = dir.join("skin.json.new");
        let mut out = fs::File::create_new(&staging).map_err(io_problem)?;
        let result = out.write_all(&bytes);
        drop(out);
        if let Err(error) = result.and_then(|()| fs::rename(&staging, dir.join("skin.json"))) {
            let _ = fs::remove_file(staging);
            return Err(io_problem(error));
        }
        Ok(())
    }
}

fn redirects(info: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        // Directory junctions can redirect a lookup without being symbolic links.
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        info.is_symlink()
    }
}

fn available(root: &Path, name: &str) -> io::Result<bool> {
    let mut path = root.to_path_buf();
    for part in name.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(info) if redirects(&info) => return Err(io::Error::other("unexpected link")),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        }
    }
    Ok(path.is_file())
}

// Interpret both separators on every OS, including when importing Windows data on the web.
fn portable(name: &str) -> bool {
    name.split(['/', '\\'])
        .all(|part| !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains([':', '\0']))
}

pub(super) fn references(
    skin: &mut Skin,
    available: impl Fn(&str) -> io::Result<bool>,
    errors: &mut Vec<SkinProblem>,
    notes: &mut Vec<SkinProblem>,
) {
    let mut check = |name: &str, at: &str| {
        if portable(name)
            && let Ok(found) = available(&name.replace('\\', "/"))
        {
            return Some(found);
        }
        errors.push(problem(
            at,
            "expected a relative path inside the skin folder without links",
        ));
        None
    };
    let mut fonts = vec![
        ("fonts.display".to_owned(), &mut skin.fonts.display),
        ("fonts.body".to_owned(), &mut skin.fonts.body),
        ("fonts.numeral".to_owned(), &mut skin.fonts.numeral),
    ];
    fonts.extend(skin.fonts.label.as_mut().map(|font| ("fonts.label".to_owned(), font)));
    let pieces = skin.cutout.iter_mut().flat_map(|cutout| cutout.pieces.iter_mut());
    fonts.extend(
        pieces
            .enumerate()
            .map(|(i, piece)| (format!("cutout.pieces[{i}].font"), &mut piece.font)),
    );
    for (role, font) in fonts {
        let at = format!("{role}.file");
        if let Some(file) = &font.file
            && check(file, &at) == Some(false)
        {
            notes.push(problem(at, "missing font, using the UI face"));
            font.file = None;
            font.family.clear();
        }
    }
    if let Some(folder) = &skin.icon.folder {
        check(folder, "icon.folder");
    }
    for (&variant, look) in &skin.looks {
        if let Some(texture) = &look.texture {
            check(&texture.file, &format!("looks.{}.texture.file", variant_name(variant)));
        }
    }
    for (key, name) in &skin.sfx {
        check(name, &format!("sfx.{key}"));
    }
}
