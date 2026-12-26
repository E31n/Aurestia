//! Analytic particles for lobby illustrations. Reconstruct living births
//! from a stable seed, so pausing costs nothing and replay needs no history.
use super::*;

pub(super) struct Systems {
    meshes: Vec<Option<Mesh>>,
    materials: Vec<J>,
    emitters: Vec<(J, Option<usize>)>,
    unit: f32,
}

#[derive(Default)]
pub(super) struct Budget {
    births: usize,
    vertices: usize,
}

fn rand(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32
}

fn curve(data: &J, t: f32, stride: usize, channel: usize, default: f32) -> f32 {
    let mut keys = list(data).chunks_exact(stride);
    let Some(mut a) = keys.next() else { return default };
    for b in keys.take(96) {
        let at = num(&a[0], 0.);
        let end = num(&b[0], 1.);
        if t <= end {
            let u = ((t - at) / (end - at).max(0.00001)).clamp(0., 1.);
            return num(&a[channel], default) * (1. - u) + num(&b[channel], default) * u;
        }
        a = b;
    }
    num(&a[channel], default)
}
fn value(v: &J, t: f32, r: f32, default: f32) -> f32 {
    match v[0].as_str() {
        Some("r") => num(&v[1], default) * (1. - r) + num(&v[2], default) * r,
        Some("c") => num(&v[1], 1.) * curve(&v[2], t, 4, 1, default),
        Some("cc") => num(&v[1], 1.) * (curve(&v[2], t, 4, 1, default) * (1. - r) + curve(&v[3], t, 4, 1, default) * r),
        _ => num(v, default),
    }
}
fn color(v: &J, t: f32, r: f32) -> Color {
    match v[0].as_str() {
        Some("g") => std::array::from_fn(|i| {
            if i == 3 {
                curve(&v[1]["a"], t, 2, 1, 1.)
            } else {
                curve(&v[1]["c"], t, 4, i + 1, 1.)
            }
        }),
        Some("r") => std::array::from_fn(|i| num(&v[1][i], 1.) * (1. - r) + num(&v[2][i], 1.) * r),
        _ => vector(v, WHITE),
    }
}

fn rotate([x, y]: Point, angle: f32) -> Point {
    let (s, c) = angle.sin_cos();
    [x * c - y * s, x * s + y * c]
}

fn position(shape: &J, seed: u32, speed: f32, age: f32) -> Point {
    let a = rand(seed ^ 1);
    let b = rand(seed ^ 2);
    let angle = num(&shape["arc"], 360.).to_radians() * a;
    let radius = num(&shape["radius"], 1.) * (1. - b * num(&shape["thickness"], 1.)).sqrt();
    let [x, y] = match shape["type"].as_str() {
        Some("box") => [a - 0.5, b - 0.5],
        Some(_) => rotate([radius, 0.], angle),
        None => [0., 0.],
    };
    let scale = vector(&shape["scale"], [1.; 3]);
    let pos = vector(&shape["pos"], [0.; 3]);
    let drift = match shape["type"].as_str() {
        Some("cone") => num(&shape["angle"], 25.).to_radians().sin(),
        Some("circle" | "sphere" | "hemisphere") => 1.,
        _ => 0.,
    };
    let [dx, dy] = rotate([age * speed * drift, 0.], angle);
    let [x, y] = rotate(
        [x * scale[0] + dx, y * scale[1] + dy],
        num(&shape["rot"][2], 0.).to_radians(),
    );
    [x + pos[0], y + pos[1]]
}

impl Systems {
    pub(super) fn read(p: &mut J, rig: &Rig) -> Self {
        let meshes = p
            .get_mut("meshes")
            .and_then(J::as_array_mut)
            .into_iter()
            .flatten()
            .take(512)
            .map(|v| Mesh::read(v, 3))
            .collect();
        let take = |p: &mut J, key: &str| {
            p.get_mut(key)
                .and_then(J::as_array_mut)
                .map(std::mem::take)
                .unwrap_or_default()
        };
        Self {
            meshes,
            materials: take(p, "materials"),
            emitters: take(p, "systems")
                .into_iter()
                .take(2048)
                .map(|s| {
                    let i = bone(rig, &s);
                    (s, i)
                })
                .collect(),
            unit: num(&p["unit"], 0.01).max(0.0001),
        }
    }

    pub(super) fn emit<'a>(
        &'a self,
        id: usize,
        frame: &Frame<'_>,
        pages: &'a [Page],
        budget: &mut Budget,
        out: &mut Vec<Draw<'a>>,
    ) {
        let Some((sys, bone)) = self.emitters.get(id) else {
            return;
        };
        let Some(time) = frame.time(sys) else { return };
        let render = &sys["render"];
        if !render.is_object() || sys["child"] == true || sys["active"] == false {
            return;
        }
        let Some(mat) = index(&sys["material"]).and_then(|i| self.materials.get(i)) else {
            return;
        };
        let clock = &sys["clock"];
        let end = num(&clock["duration"], 5.).max(0.001);
        let looping = clock["loop"] != false;
        let delay = if clock["prewarm"] == true {
            0.
        } else {
            value(&clock["startDelay"], 0., rand(id as u32), 0.)
        };
        let t = time * num(&clock["speed"], 1.) + num(&clock["prewarmWindow"], 0.) - delay;
        if t < 0. || budget.births >= 3000 || budget.vertices >= 100_000 {
            return;
        }
        let until = if looping { t } else { t.min(end) };
        let limit = index(&clock["maxAlive"]).unwrap_or(128).min(256);
        let emitter = &sys["emitter"];
        let mut m = vector(&emitter["matrix"], [0.; 12]);
        let mut scale = vector(&emitter["scale"], [1.; 3]);
        let mut tint = vector(&mat["color"], WHITE);
        if emitter["timeline"].is_object() {
            let Some(sample) = frame.sample(&emitter["timeline"], time, 20) else {
                return;
            };
            if sample.len() < 21 {
                return;
            }
            m.copy_from_slice(&sample[1..13]);
            scale.copy_from_slice(&sample[17..20]);
            if sample.len() >= 25 {
                tint.copy_from_slice(&sample[21..25]);
            }
        }
        let mesh = if render["mode"] == "mesh" {
            let Some(mesh) = index(&render["meshes"][0])
                .and_then(|i| self.meshes.get(i))
                .and_then(Option::as_ref)
            else {
                return;
            };
            Some(mesh)
        } else {
            None
        };
        let start = &sys["start"];
        let mut spawn = |birth: f32, n: u32| {
            if budget.births >= 3000 || budget.vertices >= 100_000 {
                return;
            }
            budget.births += 1;
            let seed = (id as u32).wrapping_mul(0x9e3779b9) ^ n;
            let age = t - birth;
            let phase = (birth / end).fract();
            let lifetime = value(&start["lifetime"], phase, rand(seed ^ 13), 5.);
            if age < 0. || age >= lifetime {
                return;
            }
            let u = age / lifetime;
            let tint = product(
                tint,
                product(
                    color(&start["color"], phase, rand(seed ^ 14)),
                    color(&sys["color"]["gradient"], u, rand(seed ^ 15)),
                ),
            );
            if tint[3] < 0.002 {
                return;
            }
            let Some(mut draw) = material::draw(mat, pages, frame.clock.elapsed, &[]) else {
                return;
            };
            draw.color = tint;
            let speed = value(&start["speed"], phase, rand(seed ^ 16), 5.);
            let mut pos = position(&sys["shape"], seed, speed, age);
            for (i, x) in pos.iter_mut().enumerate() {
                *x += age * value(&sys["velocity"]["linear"][i], u * 0.5, rand(seed ^ 17), 0.);
            }
            pos[1] -= 4.905 * age * age * value(&start["gravity"], u, rand(seed ^ 18), 0.);
            let size = value(&start["size"], phase, rand(seed ^ 19), 1.);
            let k = value(&sys["size"]["curve"], u, rand(seed ^ 20), 1.);
            let sx = k * value(&start["sizeXYZ"][0], phase, rand(seed ^ 21), size);
            let sy = k * value(&start["sizeXYZ"][1], phase, rand(seed ^ 22), size);
            let rotation = -value(&start["rotation"], phase, rand(seed ^ 23), 0.)
                - age * value(&sys["rotation"]["z"], u * 0.5, rand(seed ^ 24), 0.);
            let project = |x: f32, y: f32, z: f32| {
                let [x, y] = rotate([x * sx, y * sy], rotation);
                let (dx, dy) = if mesh.is_some() || render["align"] == "local" {
                    (
                        m[0] * x + m[1] * y + m[2] * z * size,
                        m[4] * x + m[5] * y + m[6] * z * size,
                    )
                } else {
                    (scale[0] * x, scale[1] * y)
                };
                let pt = [
                    m[0] * pos[0] + m[1] * pos[1] + m[3] + dx,
                    m[4] * pos[0] + m[5] * pos[1] + m[7] + dy,
                ];
                if bone.is_some() {
                    frame.follow(&sys["follow"], *bone, pt)
                } else {
                    pt.map(|x| x / self.unit)
                }
            };
            if let Some(mesh) = mesh {
                draw.points = mesh
                    .vertices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|v| project(v[0], v[1], v[2]))
                    .collect();
                draw.uv = mesh.uv.as_chunks::<2>().0.to_vec();
                draw.triangles = &mesh.triangles;
                draw.colors = &mesh.colors;
            } else {
                draw.uv = vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
                draw.points = draw.uv.iter().map(|[x, y]| project(x - 0.5, y - 0.5, 0.)).collect();
                draw.triangles = &[0, 1, 2, 2, 3, 0];
            }
            let sheet = &sys["sheet"];
            if sheet.is_object() {
                let [cols, rows] = vector(&sheet["tiles"], [1., 1.]).map(|n| n.clamp(1., 256.));
                let time = value(&sheet["frameOverTime"], u, rand(seed ^ 26), u) * num(&sheet["cycles"], 1.);
                let offset = value(&sheet["startFrame"], u, rand(seed ^ 27), 0.);
                let single = sheet["animation"] == "singleRow";
                let tile = ((time + offset).rem_euclid(1.) * cols * if single { 1. } else { rows }).floor();
                let row = if single {
                    num(&sheet["row"], (rand(seed ^ 28) * rows).floor())
                } else {
                    (tile / cols).floor()
                };
                for [x, y] in &mut draw.uv {
                    *x = (*x + tile % cols) / cols;
                    *y = 1. - (1. - *y + row) / rows;
                }
            }
            budget.vertices += draw.triangles.len();
            out.push(draw);
        };
        let emission = &sys["emission"];
        let rate = value(&emission["rate"], (until / end).fract(), 0.5, 0.);
        if rate > 0. {
            let last = (until * rate) as u32;
            for n in last.saturating_sub(limit.saturating_sub(1) as u32)..=last {
                spawn(n as f32 / rate, n);
            }
        }
        for (i, burst) in list(&emission["bursts"]).iter().take(32).enumerate() {
            let offset = num(&burst[0], 0.);
            if offset > until {
                continue;
            }
            let base = if looping {
                ((until - offset) / end).floor() * end
            } else {
                0.
            };
            let interval = num(&burst[3], 1.).max(0.001);
            let count = index(&burst[2]).unwrap_or(1);
            let last = ((until - offset - base) / interval).floor().min(if count == 0 {
                end / interval
            } else {
                count.saturating_sub(1) as f32
            }) as usize;
            let mut left = limit;
            for j in (last.saturating_sub(15)..=last).rev() {
                let seed = (i * 256 + j % 256) as u32;
                if rand(seed) > num(&burst[4], 1.) {
                    continue;
                }
                let n = (value(&burst[1], 0., rand(seed ^ 25), 0.) as usize).min(left);
                for x in 0..n {
                    spawn(base + offset + j as f32 * interval, seed * 1024 + x as u32);
                }
                left -= n;
                if left == 0 {
                    break;
                }
            }
        }
    }
}
