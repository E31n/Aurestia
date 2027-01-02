//! Embedded and verified optional skins use the same in-memory reader.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{OnceLock, PoisonError, RwLock};

use super::{Opened, Skin, SkinProblem, problem, read, variant_name};

enum Files {
    Embedded(&'static [(&'static str, &'static [u8])]),
    Installed(Vec<(&'static str, Vec<u8>)>),
}

/// A skin and its fonts, textures, icons and sounds.
pub struct PackedSkin {
    pub folder: &'static str,
    files: Files,
}

impl PackedSkin {
    pub fn file(&self, name: &str) -> Option<&[u8]> {
        match &self.files {
            Files::Embedded(files) => files.iter().find(|(path, _)| *path == name).map(|(_, data)| *data),
            Files::Installed(files) => files
                .iter()
                .find(|(path, _)| *path == name)
                .map(|(_, data)| data.as_slice()),
        }
    }

    /// Every file with its name.
    pub fn files(&self) -> Vec<(&str, &[u8])> {
        match &self.files {
            Files::Embedded(files) => files.iter().map(|(name, data)| (*name, *data)).collect(),
            Files::Installed(files) => files.iter().map(|(name, data)| (*name, data.as_slice())).collect(),
        }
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

struct Spec {
    folder: &'static str,
    files: &'static [(&'static str, usize, [u8; 32])],
}

const OPTIONAL: &[Spec] = include!(concat!(env!("OUT_DIR"), "/optional.rs"));
struct Bundle {
    skins: Vec<PackedSkin>,
    presets: Vec<String>,
}
static BUNDLE: OnceLock<Bundle> = OnceLock::new();

fn bundle(root: Option<&Path>) -> Bundle {
    let mut skins = embedded();
    let mut presets = vec!["aurestia.signal".to_owned()];
    if let Some(root) = root {
        for spec in OPTIONAL {
            if let Some(skin) = spec.load(root) {
                presets.push(format!("aurestia.{}", skin.folder));
                if skin.file("skin.json").is_some() {
                    skins.push(skin);
                }
            }
        }
    }
    Bundle { skins, presets }
}

fn current() -> &'static Bundle {
    BUNDLE.get_or_init(|| bundle(None))
}

fn embedded() -> Vec<PackedSkin> {
    include!(concat!(env!("OUT_DIR"), "/skins.rs"))
}

/// Called once by desktop startup before any renderer or engine reads its skins.
/// Only exact files from this build can claim a built-in skin ID.
pub fn load_theme_directory(root: &Path) {
    if OPTIONAL.is_empty() {
        return;
    }
    BUNDLE.get_or_init(|| bundle(Some(root)));
}

impl Spec {
    fn load(&self, root: &Path) -> Option<PackedSkin> {
        use std::io::Read;
        let mut files = Vec::with_capacity(self.files.len());
        let dir = root.join(self.folder);
        for &(path, len, expected) in self.files {
            let file = fs::File::open(dir.join(path)).ok()?;
            let meta = file.metadata().ok()?;
            if !meta.is_file() || meta.len() != len as u64 {
                return None;
            }
            let mut bytes = Vec::with_capacity(len);
            file.take(len as u64 + 1).read_to_end(&mut bytes).ok()?;
            if bytes.len() != len || <[u8; 32]>::from(Sha256::digest(&bytes)) != expected {
                return None;
            }
            files.push((path, bytes));
        }
        Some(PackedSkin {
            folder: self.folder,
            files: Files::Installed(files),
        })
    }
}

pub fn packed_skins() -> &'static [PackedSkin] {
    &current().skins
}

/// Skins of the user that were shown since the start, by their id.
static SHOWN: RwLock<Vec<&'static PackedSkin>> = RwLock::new(Vec::new());

/// The name under which [`skin_files`] finds the fonts and textures of a skin.
pub fn folder_of(id: &str) -> Option<&str> {
    id.strip_prefix("aurestia.")
        .or_else(|| id.starts_with("user.").then_some(id))
}

/// The files of a skin that came with the app, or of one that [`show_skin`] was called for.
pub fn skin_files(folder: &str) -> Option<&'static PackedSkin> {
    packed_skins().iter().find(|skin| skin.folder == folder).or_else(|| {
        let shown = SHOWN.read().unwrap_or_else(PoisonError::into_inner);
        shown.iter().copied().find(|skin| skin.folder == folder)
    })
}

/// Hands over the files of a user's skin when it is shown for the first time. The text system keeps fonts until the app
/// ends, and so does this.
pub fn show_skin(id: &str, files: Vec<(String, Vec<u8>)>) {
    if skin_files(id).is_some() {
        return;
    }
    let files = files
        .into_iter()
        .map(|(name, data)| (&*name.leak(), data))
        .collect::<Vec<(&'static str, _)>>();
    let skin = PackedSkin {
        folder: id.to_owned().leak(),
        files: Files::Installed(files),
    };
    let mut shown = SHOWN.write().unwrap_or_else(PoisonError::into_inner);
    shown.push(Box::leak(Box::new(skin)));
}

/// None means the full catalog. Never restrict user-created layouts.
pub fn bundled_presets() -> Option<&'static [String]> {
    (!OPTIONAL.is_empty()).then(|| current().presets.as_slice())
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
