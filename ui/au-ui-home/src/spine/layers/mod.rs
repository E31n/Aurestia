//! Optional local scene companions. A scene is installed only after its
//! ordered parts and texture references have been checked. Standalone Spine
//! packs continue to work without any of these files.
use super::*;
use atlas::Region;
use geometry::{Bounds, Draw, Matrix};
use serde_json::Value as J;
use std::path::Path;

mod material;
mod particles;
pub(super) use material::Material;

fn list(v: &J) -> &[J] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn num(v: &J, default: f32) -> f32 {
    v.as_f64().map_or(default, |x| x as f32)
}
fn vector<const N: usize>(v: &J, default: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| num(&v[i], default[i]))
}
fn index(v: &J) -> Option<usize> {
    usize::try_from(v.as_u64()?).ok()
}
fn product(a: Color, b: Color) -> Color {
    std::array::from_fn(|i| a[i] * b[i])
}

struct Page {
    region: Region,
    wrap: f32,
}

struct Mesh {
    vertices: Vec<f32>,
    uv: Vec<f32>,
    colors: Vec<Color>,
    triangles: Vec<u16>,
}

impl Mesh {
    fn read(v: &mut J, dimension: usize) -> Option<Self> {
        if !v.is_object() {
            return None;
        }
        let vertices: Vec<f32> = serde_json::from_value(v["vertices"].take()).ok()?;
        let triangles: Vec<u16> = serde_json::from_value(v["triangles"].take()).ok()?;
        let uv: Vec<f32> = serde_json::from_value(v["uvs"].take()).ok()?;
        let colors = if v["colors"].is_null() {
            Vec::new()
        } else {
            let flat: Vec<f32> = serde_json::from_value(v["colors"].take()).ok()?;
            flat.as_chunks::<4>().0.to_vec()
        };
        let count = vertices.len() / dimension;
        if count > 65535
            || !vertices.len().is_multiple_of(dimension)
            || !triangles.len().is_multiple_of(3)
            || uv.len() != count * 2
            || triangles.iter().any(|&i| usize::from(i) >= count)
        {
            return None;
        }
        Some(Self {
            vertices,
            uv,
            colors,
            triangles,
        })
    }
}

struct Layer {
    mesh: Mesh,
    node: J,
    bone: Option<usize>,
}
enum Entry {
    Part(usize),
    Layer(Box<Layer>),
    Particles(Vec<usize>),
}
pub(super) struct Scene {
    pub bounds: Bounds,
    entries: Vec<Entry>,
    separators: Vec<bool>,
    textures: Vec<Page>,
    particles: particles::Systems,
}

struct Frame<'a> {
    clock: &'a Clock,
    bones: Vec<Matrix>,
    local: &'a [Bone],
    role: &'static str,
}

impl Frame<'_> {
    fn time(&self, node: &J) -> Option<f32> {
        let only = node["only"].as_str();
        if only.is_some_and(|s| s != self.role) {
            return None;
        }
        let t = if only.is_some() && self.clock.playing() {
            self.clock.time
        } else {
            self.clock.elapsed
        };
        let t = t - num(&node["delay"], 0.);
        (t >= 0.).then_some(t)
    }

    fn sample(&self, timeline: &J, t: f32, active: usize) -> Option<Vec<f32>> {
        let state = &timeline["states"][self.role];
        let (track, mut t) = if state.is_object() && self.clock.playing() {
            (state, self.clock.time)
        } else {
            (timeline, t)
        };
        let end = num(&track["length"], 0.);
        let start = num(&track["loopFrom"], 0.);
        if t >= end && end > start && track["loop"] == true {
            t = start + (t - start) % (end - start);
        }
        let frames = list(&track["frames"]);
        let i = frames.partition_point(|f| num(&f[0], 0.) <= t);
        let a = frames.get(i.saturating_sub(1))?;
        if num(&a[active], 1.) < 0.5 {
            return None;
        }
        let b = frames.get(i).unwrap_or(a);
        let at = num(&a[0], 0.);
        let factor = ((t - at) / (num(&b[0], at) - at).max(0.00001)).clamp(0., 1.);
        Some(
            list(a)
                .iter()
                .take(96)
                .enumerate()
                .map(|(j, x)| {
                    let x = num(x, 0.);
                    x + (num(&b[j], x) - x) * factor
                })
                .collect(),
        )
    }

    fn follow(&self, f: &J, bone: Option<usize>, [mut x, mut y]: Point) -> Point {
        let Some(i) = bone else { return [x, y] };
        let m = self.bones[i];
        let mut angle = num(&f["angle"], 0.).to_radians();
        if f["rotation"] == true {
            angle = m.x[1].atan2(m.x[0]);
            if f["mirrored"] == true {
                angle = -angle;
            }
        }
        if f["localScale"] == true {
            let [sx, sy] = self.local[i].scale;
            x *= sx;
            y *= sy;
            if sx < 0. {
                angle += std::f32::consts::PI;
            }
        }
        let (s, c) = angle.sin_cos();
        let (u, v) = (x * c - y * s, x * s + y * c);
        let [a, b, c, d] = vector(&f["parent"], [100., 0., 0., 100.]);
        let [tx, ty] = if f["xy"] == true {
            m.pos
        } else {
            vector(&f["position"], m.pos)
        };
        [tx + a * u + b * v, ty + c * u + d * v]
    }
}

fn bone(rig: &Rig, node: &J) -> Option<usize> {
    let name = node["follow"]["bone"].as_str()?;
    rig.bone_names.iter().position(|n| n.as_ref() == name)
}

impl Scene {
    pub(super) fn load(dir: &Path, rig: &Rig, atlas: &mut Atlas) -> Option<Self> {
        let read = |name: &str| -> Option<J> {
            let path = pack::within(dir, &dir.join(name))?;
            serde_json::from_slice(&pack::read(&path, 4 << 20)?).ok()
        };
        let mut data = read("layers.json")?;
        if data["schemaVersion"] != 1 {
            return None;
        }
        let mut systems = read("layerParticles.json")
            .filter(|p| p["version"] == 1)
            .unwrap_or_default();
        let b = &data["effectBounds"];
        let min = [num(&b["x"], 0.), num(&b["y"], 0.)];
        let bounds = Bounds {
            min,
            max: [min[0] + num(&b["width"], 0.), min[1] + num(&b["height"], 0.)],
        };
        if !bounds.valid() {
            return None;
        }
        if list(&data["separators"]).len() > 64 || list(&data["draw"]).len() > 1024 {
            return None;
        }
        let separators: Vec<_> = rig
            .slot_names
            .iter()
            .map(|n| list(&data["separators"]).iter().any(|s| s == n.as_ref()))
            .collect();
        let mut parts = 0;
        let mut entries = Vec::new();
        let mut budget = 150_000usize;
        let mut particle_refs = 0;
        for entry in data["draw"].as_array_mut()? {
            if let Some(i) = index(&entry["part"]) {
                if i != parts {
                    return None;
                }
                parts += 1;
                entries.push(Entry::Part(i));
            } else if entry["particles"].is_array() {
                let ids: Vec<usize> = serde_json::from_value(entry["particles"].take()).ok()?;
                particle_refs += ids.len();
                if particle_refs > 2048 {
                    return None;
                }
                entries.push(Entry::Particles(ids));
            } else if entry["layer"].is_object() || entry["effect"].is_object() {
                let mut node = if entry["layer"].is_object() {
                    entry["layer"].take()
                } else {
                    entry["effect"].take()
                };
                if node["exact"]["shader"]["family"] == "particle" {
                    node["uvs"] = node["exact"]["uvs"].take();
                    node["shader"] = node["exact"]["shader"].take();
                }
                let mesh = Mesh::read(&mut node, 2)?;
                budget = budget.checked_sub(mesh.triangles.len() + mesh.vertices.len())?;
                entries.push(Entry::Layer(Box::new(Layer {
                    mesh,
                    bone: bone(rig, &node),
                    node,
                })));
            }
        }
        if parts != 1 + separators.iter().filter(|&&v| v).count() || entries.len() > 1024 {
            return None;
        }
        let mut textures = Vec::new();
        let mut images = Vec::new();
        let mut remaining = 128 << 20;
        for (i, item) in list(&data["textures"])
            .iter()
            .chain(list(&data["effectTextures"]))
            .chain(list(&systems["textures"]))
            .enumerate()
        {
            let name = format!("layer{i}.webp");
            if i >= 256 || item["file"] != name {
                return None;
            }
            let path = pack::within(dir, &dir.join(name))?;
            let file = std::fs::File::open(path).ok()?;
            let meta = file.metadata().ok()?;
            if !meta.is_file() || meta.len() > 32 << 20 {
                return None;
            }
            let (image, [w, h], _) = atlas::webp(file, remaining)?;
            remaining = remaining.checked_sub(image.len())?;
            let wrap = |i: usize| match item["wrap"][i].as_str() {
                Some("repeat") => 1.,
                Some("mirror") => 2.,
                _ => 0.,
            };
            textures.push(Page {
                region: Region::full(atlas.pages.len() + i, [w as f32, h as f32]),
                wrap: wrap(0) + 4. * wrap(1),
            });
            images.push(image);
        }
        let particles = particles::Systems::read(&mut systems, rig);
        atlas.pages.extend(images);
        Some(Self {
            bounds,
            entries,
            separators,
            textures,
            particles,
        })
    }

    pub(super) fn compose<'a>(&'a self, pose: &Pose<'_>, clock: &Clock, draw: Vec<Draw<'a>>) -> Vec<Draw<'a>> {
        let Some(bones) = Rig::matrices(pose) else { return draw };
        let frame = Frame {
            clock,
            bones,
            local: &pose.bones,
            role: match clock.role {
                Role::Idle => "Idle",
                Role::Touch => "Interact",
                Role::Special => "Special",
            },
        };
        let mut parts = vec![0; self.separators.len()];
        let mut part = 0;
        for &slot in &pose.order {
            part += usize::from(self.separators[slot]);
            parts[slot] = part;
        }
        let mut remap = vec![0; draw.len()];
        let mut source = draw.into_iter().enumerate().peekable();
        let mut out = Vec::new();
        let mut budget = particles::Budget::default();
        for entry in &self.entries {
            match entry {
                Entry::Part(i) => {
                    while source.peek().is_some_and(|(_, d)| parts[d.slot] == *i) {
                        let Some((old, mut d)) = source.next() else { break };
                        d.clip = d.clip.map(|index| remap[index]);
                        remap[old] = out.len();
                        out.push(d);
                    }
                }
                Entry::Layer(layer) => out.extend(layer.draw(&frame, &self.textures)),
                Entry::Particles(ids) => {
                    for &i in ids {
                        self.particles.emit(i, &frame, &self.textures, &mut budget, &mut out);
                    }
                }
            }
        }
        out
    }
}

impl Layer {
    fn draw<'a>(&'a self, frame: &Frame<'_>, pages: &'a [Page]) -> Option<Draw<'a>> {
        let v = &self.node;
        let t = frame.time(v)?;
        let anim = &v["animation"];
        let mut color = vector(&v["color"], WHITE);
        let mut transform = [1., 0., 0., 1., 0., 0.];
        let mut st = [1., 0., 1., 0.];
        let mut params = Vec::new();
        if anim.is_object() {
            params = frame.sample(anim, t, 11)?;
            transform.copy_from_slice(params.get(1..7)?);
            color.copy_from_slice(params.get(7..11)?);
            st.copy_from_slice(params.get(12..16)?);
        }
        if color[3] <= 0. {
            return None;
        }
        let [a, b, c, d, tx, ty] = transform;
        let points = self
            .mesh
            .vertices
            .as_chunks::<2>()
            .0
            .iter()
            .map(|xy| {
                let (x, y) = (xy[0], xy[1]);
                frame.follow(&v["follow"], self.bone, [a * x + b * y + tx, c * x + d * y + ty])
            })
            .collect();
        let [su, ou, sv, ov] = st;
        let [du, dv] = vector(&v["scroll"], [0.; 2]);
        let uv = self
            .mesh
            .uv
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| [p[0] * su + ou + du * t, p[1] * sv + ov + dv * t])
            .collect();
        let mut draw = material::draw(v, pages, frame.clock.elapsed, params.get(16..).unwrap_or_default())?;
        draw.points = points;
        draw.uv = uv;
        draw.color = color;
        draw.colors = &self.mesh.colors;
        draw.triangles = &self.mesh.triangles;
        Some(draw)
    }
}

#[cfg(test)]
mod tests;
