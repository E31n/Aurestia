use super::*;
use atlas::Region;
use pose::Delta;

pub(super) struct Draw<'a> {
    pub slot: usize,
    pub colors: &'a [Color],
    pub material: Option<Box<layers::Material>>,
    pub points: Vec<Point>,
    pub uv: Vec<Point>,
    pub triangles: &'a [u16],
    pub region: Option<&'a Region>,
    pub color: Color,
    pub blend: u8,
    pub clip: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub min: Point,
    pub max: Point,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            min: [f32::INFINITY; 2],
            max: [f32::NEG_INFINITY; 2],
        }
    }
}

impl Bounds {
    pub fn include(&mut self, draw: &[Draw<'_>]) {
        for d in draw.iter().filter(|d| d.region.is_some()) {
            for &[x, y] in &d.points {
                self.min = [self.min[0].min(x), self.min[1].min(y)];
                self.max = [self.max[0].max(x), self.max[1].max(y)];
            }
        }
    }
    pub fn valid(self) -> bool {
        (0..2).all(|i| (self.max[i] - self.min[i]).is_finite() && self.max[i] > self.min[i])
    }

    /// Preserve aspect ratio and a one-pixel border. Leave room for wide
    /// illustrations at 1200p, while bounding scratch space on large displays.
    pub fn frame_size(self, height: u32) -> Option<(u32, u32, f32)> {
        if !self.valid() {
            return None;
        }
        let width = self.max[0] - self.min[0];
        let tall = self.max[1] - self.min[1];
        let scale = ((height.clamp(4, 4096) - 2) as f32 / tall)
            .min(4094. / width)
            .min((4_194_304. / (width * tall)).sqrt());
        if !scale.is_finite() || scale <= 0. {
            return None;
        }
        let dimension = |size: f32| ((size * scale).ceil() as u32 + 2).min(4096);
        Some((dimension(width), dimension(tall), scale))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Matrix {
    pub pos: Point,
    pub x: Point,
    pub y: Point,
}

impl Matrix {
    fn vector(self, [x, y]: Point) -> Point {
        [self.x[0] * x + self.y[0] * y, self.x[1] * x + self.y[1] * y]
    }
    fn point(self, p: Point) -> Point {
        let [x, y] = self.vector(p);
        [x + self.pos[0], y + self.pos[1]]
    }
    fn local(pos: Point, rotation: f32, scale: Point, shear: Point) -> Self {
        let axis = |a: f32, s: f32| {
            let (sin, cos) = a.to_radians().sin_cos();
            [s * cos, s * sin]
        };
        Self {
            pos,
            x: axis(rotation + shear[0], scale[0]),
            y: axis(rotation + 90. + shear[1], scale[1]),
        }
    }
    fn inherit(mut self, mut parent: Self, mode: u8) -> Self {
        self.pos = parent.point(self.pos);
        if mode == 1 {
            return self;
        }
        if mode >= 2 {
            let [x, y] = parent.x;
            let len = x.hypot(y).max(1e-7);
            let det = x * parent.y[1] - y * parent.y[0];
            if mode == 2 {
                parent.y = [(x * parent.y[0] + y * parent.y[1]) / len, det.abs() / len];
                parent.x = [len, 0.];
            } else {
                let sign = if mode == 3 && det < 0. { -1. } else { 1. };
                parent.x = [x / len, y / len];
                parent.y = [-y / len * sign, x / len * sign];
            }
        }
        self.x = parent.vector(self.x);
        self.y = parent.vector(self.y);
        self
    }
}

fn transform(vertices: &Vertices, bones: &[Matrix], slot: usize, deltas: &[Delta<'_>]) -> Option<Vec<Point>> {
    let mut offset = 0;
    let mut points = Vec::with_capacity(vertices.len());
    for weights in vertices {
        let mut point = [0., 0.];
        for w in weights {
            let mut p = w.pos;
            for d in deltas {
                p[0] += d.get(offset);
                p[1] += d.get(offset + 1);
            }
            offset += 2;
            let [x, y] = bones.get(w.bone.unwrap_or(slot))?.point(p);
            point[0] += x * w.amount;
            point[1] += y * w.amount;
        }
        points.push(point);
    }
    Some(points)
}

impl Rig {
    fn lookup(&self, slot: usize, key: &str) -> Option<(usize, &Part)> {
        self.skins
            .iter()
            .enumerate()
            .find_map(|(s, (_, skin))| Some((s, skin.get(&slot)?.get(key)?)))
    }

    pub(super) fn geometry<'a>(&'a self, pose: &Pose<'_>, regions: &'a atlas::Regions) -> Option<Vec<Draw<'a>>> {
        let bones = Self::matrices(pose)?;
        self.attachments(pose, regions, &bones)
    }

    pub(super) fn matrices(pose: &Pose<'_>) -> Option<Vec<Matrix>> {
        let mut bones = Vec::new();
        for b in &pose.bones {
            let mut m = Matrix::local(b.pos, b.rotation, b.scale, b.shear);
            if let Some(i) = b.parent {
                m = m.inherit(*bones.get(i)?, b.inherit);
            }
            bones.push(m);
        }
        Some(bones)
    }

    fn attachments<'a>(
        &'a self,
        pose: &Pose<'_>,
        regions: &'a atlas::Regions,
        bones: &[Matrix],
    ) -> Option<Vec<Draw<'a>>> {
        let mut draw = Vec::new();
        let mut clip = None;
        let mut budget = 500_000usize;
        for &i in &pose.order {
            let slot = pose.slots.get(i)?;
            let active = clip.map(|(index, _)| index);
            if clip.is_some_and(|(_, end)| end == i) {
                clip = None;
            }
            let Some(key) = &slot.name else { continue };
            let Some((s, part)) = self.lookup(i, key) else { continue };
            let mut shape = &part.shape;
            let mut deform = (s, i, key.clone());
            // Limit link depth so a cyclic named-skin reference stays local.
            for _ in 0..16 {
                let Shape::Link {
                    skin,
                    parent,
                    deform: inherit,
                } = shape
                else {
                    break;
                };
                let Some((id, (_, data))) = self.skins.iter().enumerate().find(|(_, (n, _))| n == skin) else {
                    break;
                };
                let Some(base) = data.get(&i).and_then(|parts| parts.get(parent)) else {
                    break;
                };
                if *inherit {
                    deform = (id, i, parent.clone());
                }
                shape = &base.shape;
            }
            let delta = pose.deforms.get(&deform).map_or(&[][..], Vec::as_slice);
            let mut d = Draw {
                slot: i,
                colors: &[],
                material: None,
                points: Vec::new(),
                uv: Vec::new(),
                triangles: &[],
                region: None,
                color: std::array::from_fn(|c| part.color[c] * slot.color[c]),
                blend: slot.blend,
                clip: active,
            };
            if let Shape::Clip { end, vertices } = shape {
                if vertices.len() > 2048 {
                    continue;
                }
                d.points = transform(vertices, bones, slot.bone, delta)?;
                clip = Some((draw.len(), *end));
                draw.push(d);
                continue;
            }
            let Some(r) = regions.get(part.path.as_ref()) else {
                continue;
            };
            d.region = Some(r);
            match shape {
                Shape::Quad {
                    pos,
                    rotation,
                    scale,
                    size,
                } => {
                    let m = Matrix::local(*pos, *rotation, *scale, [0.; 2]).inherit(*bones.get(slot.bone)?, 0);
                    let axis = |i: usize, v: f32| {
                        let length = if size[i] > 0. { size[i] } else { r.original[i] };
                        ((r.offset[i] + v * r.size[i]) / r.original[i] - 0.5) * length
                    };
                    for [u, v] in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]] {
                        d.points.push(m.point([axis(0, u), axis(1, 1. - v)]));
                        d.uv.push(r.uv([u, v]));
                    }
                    d.triangles = &[0, 1, 2, 2, 3, 0];
                }
                Shape::Mesh {
                    uv,
                    triangles,
                    vertices,
                } => {
                    d.points = transform(vertices, bones, slot.bone, delta)?;
                    d.uv = uv.iter().map(|&p| r.mesh_uv(p)).collect();
                    d.triangles = triangles;
                }
                _ => continue,
            }
            budget = budget.checked_sub(d.points.len() + d.triangles.len())?;
            if d.points.iter().chain(&d.uv).flatten().any(|x| !x.is_finite()) {
                return None;
            }
            draw.push(d);
        }
        Some(draw)
    }
}
