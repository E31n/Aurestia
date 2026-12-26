use super::*;

pub(super) struct Pose<'a> {
    pub bones: Vec<Bone>,
    pub slots: Vec<Slot>,
    pub order: Vec<usize>,
    pub deforms: HashMap<(usize, usize, Name), Vec<Delta<'a>>>,
}

// Keep sparse keys as slices. In particular an invalid file's offset never
// controls the size of an allocation.
#[derive(Clone, Copy)]
pub(super) struct Delta<'a> {
    offset: usize,
    values: &'a [f32],
    weight: f32,
}

impl Delta<'_> {
    pub fn get(&self, i: usize) -> f32 {
        i.checked_sub(self.offset)
            .and_then(|j| self.values.get(j))
            .copied()
            .unwrap_or(0.)
            * self.weight
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn angle(a: f32, b: f32, t: f32) -> f32 {
    a + ((b - a + 180.).rem_euclid(360.) - 180.) * t
}
fn mix<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|i| lerp(a[i], b[i], t))
}

impl Curve {
    fn sample(self, x: f32) -> f32 {
        match self {
            Self::Linear => x,
            Self::Stepped => 0.,
            Self::Bezier([x1, y1, x2, y2]) => {
                let cubic = |t: f32, a: f32, b: f32| {
                    let u = 1. - t;
                    t * (3. * u * u * a + t * (3. * u * b + t))
                };
                let (mut lo, mut hi) = (0., 1.);
                for _ in 0..14 {
                    let mid = (lo + hi) * 0.5;
                    if cubic(mid, x1, x2) < x {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                cubic((lo + hi) * 0.5, y1, y2)
            }
        }
    }
}

impl Track {
    fn sample(&self, time: f32) -> Option<(&Value, &Value, f32)> {
        let split = self.keys.partition_point(|key| key.time <= time);
        let a = &self.keys[split.checked_sub(1)?];
        let b = self.keys.get(split).unwrap_or(a);
        let t = if time > a.time && b.time > a.time {
            a.curve.sample((time - a.time) / (b.time - a.time))
        } else {
            0.
        };
        Some((&a.value, &b.value, t))
    }
}

fn reorder(order: &mut [usize], offsets: &[(usize, i32)]) {
    let mut moved = vec![false; order.len()];
    order.fill(usize::MAX);
    for &(from, offset) in offsets {
        let Some(to) = from.checked_add_signed(offset as isize) else {
            continue;
        };
        if from < order.len() && to < order.len() && !moved[from] && order[to] == usize::MAX {
            order[to] = from;
            moved[from] = true;
        }
    }
    let remaining = (0..order.len()).filter(|&i| !moved[i]);
    for (slot, i) in order.iter_mut().filter(|v| **v == usize::MAX).zip(remaining) {
        *slot = i;
    }
}

impl Rig {
    pub(super) fn pose(&self, animation: Option<usize>, time: f32) -> Pose<'_> {
        let mut p = Pose {
            bones: self.bones.clone(),
            slots: self.slots.clone(),
            order: (0..self.slots.len()).collect(),
            deforms: HashMap::new(),
        };
        let Some(a) = animation.and_then(|i| self.animations.get(i)) else {
            return p;
        };
        for track in &a.tracks {
            let Some((a, b, t)) = track.sample(time) else { continue };
            match (&track.target, a, b) {
                (Target::Bone(i, kind), Value::Numbers(x), Value::Numbers(y)) => {
                    let Some(bone) = p.bones.get_mut(*i) else { continue };
                    let v = mix(*x, *y, t);
                    match kind {
                        0 => bone.rotation += angle(x[0], y[0], t),
                        1 => bone.pos = [bone.pos[0] + v[0], bone.pos[1] + v[1]],
                        2 => bone.scale = [bone.scale[0] * v[0], bone.scale[1] * v[1]],
                        _ => bone.shear = [bone.shear[0] + v[0], bone.shear[1] + v[1]],
                    }
                }
                (Target::Attachment(i), Value::Attachment(name), _) => {
                    if let Some(s) = p.slots.get_mut(*i) {
                        s.name = name.clone();
                    }
                }
                (Target::Color(i), Value::Numbers(x), Value::Numbers(y)) => {
                    if let Some(s) = p.slots.get_mut(*i) {
                        s.color = mix(*x, *y, t);
                    }
                }
                (Target::Order, Value::Order(offsets), _) => reorder(&mut p.order, offsets),
                (Target::Deform(s, i, key), Value::Deform(x, a), Value::Deform(y, b)) => {
                    p.deforms.insert(
                        (*s, *i, key.clone()),
                        vec![
                            Delta {
                                offset: *x,
                                values: a,
                                weight: 1. - t,
                            },
                            Delta {
                                offset: *y,
                                values: b,
                                weight: t,
                            },
                        ],
                    );
                }
                _ => {}
            }
        }
        p
    }
}

impl<'a> Pose<'a> {
    pub fn mix(&mut self, idle: &Self, t: f32) {
        for (a, b) in self.bones.iter_mut().zip(&idle.bones) {
            a.pos = mix(a.pos, b.pos, t);
            a.scale = mix(a.scale, b.scale, t);
            a.shear = mix(a.shear, b.shear, t);
            a.rotation = angle(a.rotation, b.rotation, t);
        }
        for (a, b) in self.slots.iter_mut().zip(&idle.slots) {
            a.color = mix(a.color, b.color, t);
            if t >= 0.5 {
                a.name = b.name.clone();
            }
        }
        if t >= 0.5 {
            self.order.clone_from(&idle.order);
        }
        for delta in self.deforms.values_mut().flatten() {
            delta.weight *= 1. - t;
        }
        for (key, deltas) in &idle.deforms {
            self.deforms
                .entry(key.clone())
                .or_default()
                .extend(deltas.iter().map(|d| Delta {
                    weight: d.weight * t,
                    ..*d
                }));
        }
    }
}
