//! Local L2D packs use Spine 3.8 skeletons, an atlas and PNG or WebP pages. Cubism
//! .moc3 is a different format requiring the proprietary Cubism SDK.
//! Both readers feed one pose evaluator. No pack scripts or event audio run.

mod atlas;
mod binary;
mod geometry;
mod gpu;
mod json;
mod layers;
pub(crate) mod library;
mod pack;
mod pose;
mod raster;
mod sheet;
#[cfg(test)]
mod tests;

pub(crate) use pack::probe;
/// Minimum backing height of a displayed lobby rig. Import probes stay small.
pub(crate) const LOBBY_HEIGHT: u32 = 1200;
use std::collections::HashMap;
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
    bone_names: Vec<Name>,
    slot_names: Vec<Name>,
    roles: std::sync::OnceLock<[Option<usize>; 3]>,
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
        *self.roles.get_or_init(|| self.find_roles())
    }

    fn find_roles(&self) -> [Option<usize>; 3] {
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

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    #[default]
    Idle,
    Touch,
    Special,
}

#[derive(Default)]
pub(crate) struct Clock {
    last: Option<u64>,
    elapsed: f32,
    idle: f32,
    time: f32,
    role: Role,
}

impl Clock {
    pub fn start(&mut self, role: Role) {
        self.role = role;
        self.last = None;
        self.time = 0.;
    }

    pub fn playing(&self) -> bool {
        self.role != Role::Idle
    }

    fn tick(&mut self, now: u64, paused: bool, still: bool, rig: &Rig) {
        if still {
            *self = Self::default();
            return;
        }
        if paused && !self.playing() {
            self.last = None;
            return;
        }
        let dt = self
            .last
            .replace(now)
            .map_or(0., |last| now.saturating_sub(last).min(100) as f32 / 1000.);
        self.elapsed += dt;
        let roles = rig.roles();
        if let Some(idle) = roles[0] {
            self.idle = (self.idle + dt) % rig.animations[idle].duration.max(0.001);
        }
        if self.playing() {
            self.time += dt;
            if roles[self.role as usize].is_none_or(|i| self.time >= rig.animations[i].duration) {
                self.role = Role::Idle;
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
            && let Some(i) = roles[self.role as usize]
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
    gpu: Option<Box<gpu::Renderer>>,
    tried_gpu: bool,
    layers: Option<layers::Scene>,
    pub(crate) hit: Option<RgbaImage>,
}

impl Runtime {
    fn new(rig: Rig, atlas: Atlas) -> Option<Self> {
        // Keep a stable view across cues. Also grow to include any extremes
        // missed by these samples during actual playback.
        let mut bounds = geometry::Bounds::default();
        for i in rig.roles().into_iter().flatten() {
            for n in 0..=8 {
                let pose = rig.pose(Some(i), rig.animations[i].duration * (n as f32 / 8.));
                bounds.include(&rig.geometry(&pose, &atlas.regions)?);
            }
        }
        if !bounds.valid() {
            bounds.include(&rig.geometry(&rig.pose(None, 0.), &atlas.regions)?);
        }
        bounds.valid().then(|| Self {
            rig,
            atlas,
            bounds,
            clock: Clock::default(),
            gpu: None,
            tried_gpu: false,
            layers: None,
            hit: None,
        })
    }

    pub fn frame(&mut self, height: u32, now: u64, paused: bool, still: bool) -> Option<RgbaImage> {
        self.clock.tick(now, paused, still, &self.rig);
        self.draw(height)
    }

    fn draw(&mut self, height: u32) -> Option<RgbaImage> {
        let pose = self.clock.pose(&self.rig);
        let geometry = self.rig.geometry(&pose, &self.atlas.regions)?;
        let geometry = if let Some(scene) = &self.layers {
            scene.compose(&pose, &self.clock, geometry)
        } else {
            self.bounds.include(&geometry);
            geometry
        };
        let try_gpu = height >= 320 && !self.tried_gpu;
        if try_gpu {
            self.tried_gpu = true;
            self.gpu = gpu::Renderer::new(&mut self.atlas.pages).map(Box::new);
        }
        if let Some(gpu) = self.gpu.as_mut()
            && let Some(image) = gpu.render(&self.atlas, &geometry, self.bounds, height)
        {
            return Some(image);
        }
        if try_gpu || self.gpu.is_some() {
            // Initialization can fail midway through the upload. Recover on
            // this worker, just once, for both partial uploads and device loss.
            self.gpu = None;
            for page in &mut self.atlas.pages {
                page.use_cpu()?;
            }
        }
        raster::render(&self.atlas, &geometry, self.bounds, height)
    }
}
