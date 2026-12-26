//! Local L2D packs use Spine 3.8 skeletons, an atlas and PNG or WebP pages. Cubism
//! .moc3 is a different format requiring the proprietary Cubism SDK.
//! Both readers feed one pose evaluator. No pack scripts or event audio run.

mod atlas;
mod binary;
mod geometry;
mod json;
mod pose;
mod raster;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use atlas::Atlas;
use image::RgbaImage;
use pose::Pose;

type Name = Arc<str>;
type Point = [f32; 2];
type Color = [f32; 4];
type Skin = HashMap<usize, HashMap<Name, Part>>;
const WHITE: Color = [1.; 4];

#[derive(Default)]
struct Rig {
    bones: Vec<Bone>,
    slots: Vec<Slot>,
    skins: Vec<(Name, Skin)>,
    animations: Vec<Animation>,
}

#[derive(Clone, Copy)]
struct Bone {
    parent: Option<usize>,
    pos: Point,
    rotation: f32,
    scale: Point,
    shear: Point,
    inherit: u8,
}

#[derive(Clone)]
struct Slot {
    bone: usize,
    color: Color,
    name: Option<Name>,
    blend: u8,
}

struct Part {
    path: Name,
    color: Color,
    shape: Shape,
}

enum Shape {
    Quad {
        pos: Point,
        rotation: f32,
        scale: Point,
        size: Point,
    },
    Mesh {
        uv: Vec<Point>,
        triangles: Vec<u16>,
        vertices: Vertices,
    },
    Link {
        skin: Name,
        parent: Name,
        deform: bool,
    },
    Clip {
        end: usize,
        vertices: Vertices,
    },
}

type Vertices = Vec<Vec<Weight>>;

struct Weight {
    bone: Option<usize>,
    pos: Point,
    amount: f32,
}

struct Animation {
    name: Name,
    duration: f32,
    tracks: Vec<Track>,
}

struct Track {
    target: Target,
    keys: Vec<Key>,
}

enum Target {
    Bone(usize, u8),
    Color(usize),
    Attachment(usize),
    Deform(usize, usize, Name),
    Order,
}

struct Key {
    time: f32,
    curve: Curve,
    value: Value,
}

enum Value {
    Numbers([f32; 4]),
    Attachment(Option<Name>),
    Deform(usize, Vec<f32>),
    Order(Vec<(usize, i32)>),
}

#[derive(Clone, Copy)]
enum Curve {
    Linear,
    Stepped,
    Bezier([f32; 4]),
}

impl Animation {
    fn add(&mut self, target: Target, keys: Vec<Key>) {
        if let Some(last) = keys.last() {
            self.duration = self.duration.max(last.time);
            self.tracks.push(Track { target, keys });
        }
    }
}

impl Rig {
    fn roles(&self) -> [Option<usize>; 3] {
        let find = |aliases: &[&str]| {
            self.animations
                .iter()
                .enumerate()
                .filter_map(|(i, a)| {
                    let name = a.name.to_ascii_lowercase();
                    let leaf = name.rsplit(['/', '\\']).next()?;
                    let stem = leaf.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '_' | '-' | ' '));
                    let rank = aliases.iter().position(|s| *s == stem)?;
                    Some((leaf != stem, rank, i))
                })
                .min()
                .map(|(_, _, i)| i)
        };
        let touch = find(&["interact", "touch", "tap", "talk"]);
        let special = find(&["special", "skill", "attack", "burst"]);
        let idle = find(&["idle", "relax", "loop", "default"])
            .or_else(|| (0..self.animations.len()).find(|&i| Some(i) != touch && Some(i) != special));
        [idle, touch, special]
    }
}

#[derive(Default)]
pub(crate) struct Clock {
    last: Option<u64>,
    idle: f32,
    time: f32,
    role: usize,
}

impl Clock {
    pub fn start(&mut self, role: usize) {
        self.role = role;
        self.last = None;
        self.time = 0.;
    }

    pub fn playing(&self) -> bool {
        self.role != 0
    }

    fn tick(&mut self, now: u64, paused: bool, still: bool, rig: &Rig) {
        if still {
            *self = Self::default();
            return;
        }
        if paused && self.role == 0 {
            self.last = None;
            return;
        }
        let dt = self
            .last
            .replace(now)
            .map_or(0., |last| now.saturating_sub(last).min(100) as f32 / 1000.);
        let roles = rig.roles();
        if let Some(idle) = roles[0] {
            self.idle = (self.idle + dt) % rig.animations[idle].duration.max(0.001);
        }
        if self.playing() {
            self.time += dt;
            if roles[self.role].is_none_or(|i| self.time >= rig.animations[i].duration) {
                self.role = 0;
                if paused {
                    self.last = None;
                }
            }
        }
    }

    fn pose<'a>(&self, rig: &'a Rig) -> Pose<'a> {
        let roles = rig.roles();
        let idle = rig.pose(roles[0], self.idle);
        if self.playing()
            && let Some(i) = roles[self.role]
        {
            let mut pose = rig.pose(Some(i), self.time);
            let duration = rig.animations[i].duration;
            let fade = (duration * 0.4).clamp(0.001, 0.2);
            let t = (1. - (duration - self.time) / fade).clamp(0., 1.);
            if t > 0. {
                pose.mix(&idle, t * t * (3. - 2. * t));
            }
            return pose;
        }
        idle
    }
}

pub(crate) struct Runtime {
    rig: Rig,
    atlas: Atlas,
    bounds: geometry::Bounds,
    pub clock: Clock,
    canvas: RgbaImage,
}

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
        let pma =
            model(&dir).is_some_and(|m| path.file_name() == Some(m.skeleton.file.as_ref()) && m.premultiplied_alpha);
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
        Self::new(rig, atlas)
    }

    fn new(rig: Rig, atlas: Atlas) -> Option<Self> {
        // Keep a stable view across cues. Also grow to include any extremes
        // missed by these samples during actual playback.
        let mut bounds = geometry::Bounds::default();
        for i in rig.roles().into_iter().flatten() {
            for n in 0..=8 {
                let pose = rig.pose(Some(i), rig.animations[i].duration * (n as f32 / 8.));
                bounds.include(&rig.geometry(&pose, &atlas)?);
            }
        }
        if !bounds.valid() {
            bounds.include(&rig.geometry(&rig.pose(None, 0.), &atlas)?);
        }
        bounds.valid().then(|| Self {
            rig,
            atlas,
            bounds,
            clock: Clock::default(),
            canvas: RgbaImage::new(0, 0),
        })
    }

    pub fn frame(&mut self, height: u32, now: u64, paused: bool, still: bool) -> Option<RgbaImage> {
        self.clock.tick(now, paused, still, &self.rig);
        self.draw(height)
    }

    fn draw(&mut self, height: u32) -> Option<RgbaImage> {
        let pose = self.clock.pose(&self.rig);
        let geometry = self.rig.geometry(&pose, &self.atlas)?;
        self.bounds.include(&geometry);
        raster::render(&mut self.canvas, &self.atlas, &geometry, self.bounds, height)
    }
}

fn read(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn within(dir: &Path, path: &Path) -> Option<PathBuf> {
    let path = path.canonicalize().ok()?;
    path.starts_with(dir).then_some(path)
}

fn extension(path: &Path, ext: &str) -> bool {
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
