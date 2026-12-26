//! Resolve files relative to the selected skeleton. Metadata can name a
//! sibling skeleton but cannot reference a different directory.
use super::*;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

impl Runtime {
    pub fn open(path: &Path) -> Option<Self> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .ok()?;
        let bytes = read(path, 12 << 20)?;
        let rig = if extension(path, "skel") {
            binary::parse(&bytes)?
        } else {
            json::parse(&bytes)?
        };
        drop(bytes);
        let atlas = path.with_extension("atlas");
        let atlas = if atlas.is_file() { atlas } else { unique(&dir, "atlas")? };
        let data = read(&within(&dir, &atlas)?, 2 << 20)?;
        let metadata = model(&dir).filter(|m| path.file_name() == Some(std::ffi::OsStr::new(&m.skeleton.file)));
        let pma = metadata.as_ref().is_some_and(|m| m.premultiplied_alpha);
        let atlas = Atlas::parse(std::str::from_utf8(&data).ok()?, pma, |name, remaining| {
            let file = within(&dir, &dir.join(name))?;
            let page = File::open(file).ok()?;
            let meta = page.metadata().ok()?;
            if !meta.is_file() || meta.len() > 32 << 20 {
                return None;
            }
            if extension(Path::new(name), "webp") {
                atlas::webp(page, remaining)
            } else {
                au_ui_kit::clip::atlas_page(std::io::BufReader::new(page), remaining)
            }
        })?;
        let mut runtime = Self::new(rig, atlas)?;
        if metadata.is_some()
            && let Some(scene) = layers::Scene::load(&dir, &runtime.rig, &mut runtime.atlas)
        {
            runtime.bounds = scene.bounds;
            runtime.layers = Some(scene);
        }
        // Clicks target solid parts of the idle character, never the surrounding effects.
        if let Some(geometry) = runtime.rig.geometry(&runtime.clock.pose(&runtime.rig), &runtime.atlas)
            && let Some(mut mask) = raster::render(&mut runtime.canvas, &runtime.atlas, &geometry, runtime.bounds, 160)
        {
            // Some packs attach opaque scenery directly to skeleton slots.
            // Keep the outside margins of these illustrations click-through.
            let margin = if runtime.layers.is_some() { mask.width() / 6 } else { 0 };
            let right = mask.width() - margin;
            for (x, _, pixel) in mask.enumerate_pixels_mut() {
                pixel[3] = if (margin..right).contains(&x) && pixel[3] >= 128 {
                    255
                } else {
                    0
                };
            }
            runtime.hit = Some(mask);
        }
        Some(runtime)
    }
}

pub(super) fn read(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

pub(super) fn within(dir: &Path, path: &Path) -> Option<PathBuf> {
    let path = path.canonicalize().ok()?;
    path.starts_with(dir).then_some(path)
}

pub(super) fn extension(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn unique(dir: &Path, ext: &str) -> Option<PathBuf> {
    let mut entries = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|p| extension(p, ext));
    let first = entries.next()?;
    entries.next().is_none().then_some(first)
}

// A model folder can also contain an entrance skeleton and layer metadata.
// Store only the main skeleton's path, just as for a standalone file pick.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    skeleton: ModelFile,
    #[serde(default)]
    premultiplied_alpha: bool,
}

#[derive(serde::Deserialize)]
struct ModelFile {
    file: String,
}

fn model(dir: &Path) -> Option<Model> {
    let file = within(dir, &dir.join("model.json"))?;
    let model: Model = serde_json::from_slice(&read(&file, 256 << 10)?).ok()?;
    let name = &model.skeleton.file;
    if name.contains(['/', '\\', ':']) || !(extension(Path::new(name), "skel") || extension(Path::new(name), "json")) {
        return None;
    }
    Some(model)
}

pub(super) fn skeleton_path(model_json: &Path) -> Option<PathBuf> {
    let dir = model_json.parent()?;
    let root = dir.canonicalize().ok()?;
    let meta = model(&root)?;
    let file = dir.join(meta.skeleton.file);
    within(&root, &file)
}

pub(crate) fn probe(path: &Path) -> Option<PathBuf> {
    let file = if path.is_dir() || path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("model.json")) {
        let dir = if path.is_dir() { path } else { path.parent()? };
        let root = dir.canonicalize().ok()?;
        let file = model(&root)
            .map(|m| dir.join(m.skeleton.file))
            .or_else(|| {
                ["skeleton.skel", "skeleton.json"]
                    .map(|name| dir.join(name))
                    .into_iter()
                    .find(|p| p.is_file())
            })
            .or_else(|| unique(dir, "skel"))
            .or_else(|| unique(dir, "json"))?;
        within(&root, &file)?;
        file
    } else {
        path.to_owned()
    };
    if !(extension(&file, "skel") || extension(&file, "json")) {
        return None;
    }
    let mut runtime = Runtime::open(&file)?;
    let frame = runtime.draw(256)?;
    frame.pixels().any(|p| p[3] > 0).then_some(file)
}
