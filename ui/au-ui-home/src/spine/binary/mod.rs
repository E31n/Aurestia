//! Big-endian Spine 3.8 stream. Counts are untrusted. Read progressively,
//! including skipped records, so a truncated group cannot shift the next one.
mod animation;
#[cfg(test)]
mod tests;

use super::*;

struct Reader<'a> {
    data: &'a [u8],
    strings: Vec<Name>,
    extra: bool,
    audio: Vec<bool>,
    keys: usize,
    weights: usize,
}

pub(super) fn parse(data: &[u8]) -> Option<Rig> {
    let mut r = Reader {
        data,
        strings: vec![],
        extra: false,
        audio: vec![],
        keys: 0,
        weights: 0,
    };
    r.string()?;
    if !r.string()?.starts_with("3.8.") {
        return None;
    }
    r.skip(16)?;
    r.extra = r.byte()? != 0;
    if r.extra {
        r.skip(4)?;
        r.string()?;
        r.string()?;
    }
    for _ in 0..r.count()? {
        let s = r.string()?;
        r.strings.push(s);
    }
    let mut rig = Rig::default();
    let n = r.count()?;
    if n == 0 || n > 8192 {
        return None;
    }
    for i in 0..n {
        rig.bone_names.push(r.string()?);
        let parent = if i == 0 {
            None
        } else {
            let p = r.uint()?;
            if p >= i {
                return None;
            }
            Some(p)
        };
        rig.bones.push(Bone {
            parent,
            rotation: r.float()?,
            pos: r.pair()?,
            scale: r.pair()?,
            shear: r.pair()?,
            inherit: {
                r.skip(4)?;
                r.byte()?
            },
        });
        r.skip(1)?;
        if r.extra {
            r.skip(4)?;
        }
    }
    let n = r.count()?;
    if n == 0 || n > 8192 {
        return None;
    }
    for _ in 0..n {
        rig.slot_names.push(r.string()?);
        let bone = r.uint()?;
        rig.bones.get(bone)?;
        let color = r.color()?;
        r.skip(4)?;
        rig.slots.push(Slot {
            bone,
            color,
            name: r.reference()?,
            blend: r.byte()?,
        });
    }
    // Constraint setup is parsed for alignment. Unsolved bones retain FK.
    for record in [12, 42, 23] {
        for _ in 0..r.count()? {
            r.string()?;
            r.uint()?;
            r.byte()?;
            r.indices()?;
            r.uint()?;
            r.skip(record)?;
        }
    }
    let n = r.count()?;
    if n != 0 {
        rig.skins.push(("default".into(), r.skin(n)?));
    }
    let n = r.count()?;
    if n > 255 {
        return None;
    }
    for _ in 0..n {
        let name = r.reference()??;
        for _ in 0..4 {
            r.indices()?;
        }
        let n = r.count()?;
        rig.skins.push((name, r.skin(n)?));
    }
    for _ in 0..r.count()? {
        r.reference()?;
        r.uint()?;
        r.skip(4)?;
        r.string()?;
        let audio = !r.string()?.is_empty();
        if audio {
            r.skip(8)?;
        }
        r.audio.push(audio);
    }
    for _ in 0..r.count()? {
        rig.animations.push(r.animation()?);
    }
    r.data.is_empty().then_some(rig)
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.data.split_at_checked(n)?;
        self.data = tail;
        Some(head)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn uint(&mut self) -> Option<usize> {
        let mut n = 0usize;
        for shift in (0..=28).step_by(7) {
            let b = self.byte()?;
            if shift == 28 && b > 15 {
                return None;
            }
            n |= usize::from(b & 127) << shift;
            if b < 128 {
                return Some(n);
            }
        }
        None
    }
    fn count(&mut self) -> Option<usize> {
        let n = self.uint()?;
        (n <= 262_144 && n <= self.data.len()).then_some(n)
    }
    fn indices(&mut self) -> Option<()> {
        for _ in 0..self.count()? {
            self.uint()?;
        }
        Some(())
    }
    fn string(&mut self) -> Option<Name> {
        let n = self.uint()?.saturating_sub(1);
        if n > 65535 {
            return None;
        }
        Some(std::str::from_utf8(self.take(n)?).ok()?.into())
    }
    fn reference(&mut self) -> Option<Option<Name>> {
        let n = self.uint()?;
        if n == 0 {
            Some(None)
        } else {
            Some(Some(self.strings.get(n - 1)?.clone()))
        }
    }
    fn float(&mut self) -> Option<f32> {
        let n = f32::from_be_bytes(self.take(4)?.try_into().ok()?);
        n.is_finite().then_some(n)
    }
    fn pair(&mut self) -> Option<Point> {
        Some([self.float()?, self.float()?])
    }
    fn color(&mut self) -> Option<Color> {
        let rgba: [u8; 4] = self.take(4)?.try_into().ok()?;
        Some(rgba.map(|n| n as f32 / 255.))
    }

    fn vertices(&mut self, n: usize) -> Option<Vertices> {
        let weighted = self.byte()? != 0;
        if n > 65535 {
            return None;
        }
        let mut vertices = Vec::new();
        for _ in 0..n {
            let count = if weighted { self.count()? } else { 1 };
            self.weights += count;
            if self.weights > 500_000 || count == 0 {
                return None;
            }
            let mut weights = Vec::new();
            for _ in 0..count {
                weights.push(Weight {
                    bone: if weighted { Some(self.uint()?) } else { None },
                    pos: self.pair()?,
                    amount: if weighted { self.float()? } else { 1. },
                });
            }
            vertices.push(weights);
        }
        Some(vertices)
    }

    fn skin(&mut self, n: usize) -> Option<Skin> {
        let mut skin = Skin::new();
        for _ in 0..n {
            let slot = self.uint()?;
            for _ in 0..self.count()? {
                let key = self.reference()??;
                let mut path = self.reference()?.unwrap_or_else(|| key.clone());
                let mut color = WHITE;
                let kind = self.byte()?;
                if matches!(kind, 0 | 2 | 3) {
                    path = self.reference()?.unwrap_or(path);
                    if kind != 0 {
                        color = self.color()?;
                    }
                }
                let shape = match kind {
                    0 => {
                        let quad = Shape::Quad {
                            rotation: self.float()?,
                            pos: self.pair()?,
                            scale: self.pair()?,
                            size: self.pair()?,
                        };
                        color = self.color()?;
                        quad
                    }
                    2 => {
                        let n = self.count()?;
                        let uv = (0..n).map(|_| self.pair()).collect::<Option<_>>()?;
                        let len = self.count()?;
                        let triangles = self
                            .take(2 * len)?
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .copied()
                            .map(u16::from_be_bytes)
                            .collect();
                        let vertices = self.vertices(n)?;
                        self.uint()?;
                        if self.extra {
                            let edges = self.count()?;
                            self.skip(2 * edges + 8)?;
                        }
                        Shape::Mesh {
                            uv,
                            triangles,
                            vertices,
                        }
                    }
                    3 => {
                        let link = Shape::Link {
                            skin: self.reference()?.unwrap_or_else(|| "default".into()),
                            parent: self.reference()??,
                            deform: self.byte()? != 0,
                        };
                        if self.extra {
                            self.skip(8)?;
                        }
                        link
                    }
                    1 | 4 | 6 => {
                        if kind == 4 {
                            self.skip(2)?;
                        }
                        let end = if kind == 6 { self.uint()? } else { 0 };
                        let count = self.count()?;
                        let vertices = self.vertices(count)?;
                        if kind == 4 {
                            self.skip(count / 3 * 4)?;
                        }
                        if self.extra {
                            self.skip(4)?;
                        }
                        if kind != 6 {
                            continue;
                        }
                        Shape::Clip { vertices, end }
                    }
                    5 => {
                        self.skip(if self.extra { 16 } else { 12 })?;
                        continue;
                    }
                    _ => return None,
                };
                skin.entry(slot).or_default().insert(key, Part { path, color, shape });
            }
        }
        Some(skin)
    }
}
