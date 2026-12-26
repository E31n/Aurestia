use super::*;

impl Reader<'_> {
    fn curve(&mut self) -> Option<Curve> {
        Some(match self.byte()? {
            0 => Curve::Linear,
            1 => Curve::Stepped,
            2 => Curve::Bezier([self.float()?, self.float()?, self.float()?, self.float()?]),
            _ => return None,
        })
    }
    fn frames(&mut self, animated: bool, mut read: impl FnMut(&mut Self) -> Option<Value>) -> Option<Vec<Key>> {
        let n = self.count()?;
        self.keys += n;
        if self.keys > 400_000 {
            return None;
        }
        let mut keys = Vec::new();
        for i in 0..n {
            let time = self.float()?;
            let value = read(self)?;
            let curve = if animated && i + 1 < n {
                self.curve()?
            } else {
                Curve::Linear
            };
            keys.push(Key { time, curve, value });
        }
        Some(keys)
    }

    fn constraint(&mut self, anim: &mut Animation, size: usize) -> Option<()> {
        let n = self.count()?;
        for i in 0..n {
            anim.duration = anim.duration.max(self.float()?);
            self.skip(size)?;
            if i + 1 < n {
                self.curve()?;
            }
        }
        Some(())
    }

    pub(super) fn animation(&mut self) -> Option<Animation> {
        let mut anim = Animation {
            name: self.string()?,
            duration: 0.,
            tracks: Vec::new(),
        };
        for _ in 0..self.count()? {
            let slot = self.uint()?;
            for _ in 0..self.count()? {
                let kind = self.byte()?;
                match kind {
                    0 => anim.add(
                        Target::Attachment(slot),
                        self.frames(false, |r| Some(Value::Attachment(r.reference()?)))?,
                    ),
                    1 | 2 => anim.add(
                        Target::Color(slot),
                        self.frames(true, |r| {
                            let color = r.color()?;
                            if kind == 2 {
                                r.skip(4)?;
                            }
                            Some(Value::Numbers(color))
                        })?,
                    ),
                    _ => return None,
                }
            }
        }
        for _ in 0..self.count()? {
            let bone = self.uint()?;
            for _ in 0..self.count()? {
                let kind = self.byte()?;
                if kind > 3 {
                    return None;
                }
                anim.add(
                    Target::Bone(bone, kind),
                    self.frames(true, |r| {
                        let x = r.float()?;
                        let y = if kind == 0 { 0. } else { r.float()? };
                        Some(Value::Numbers([x, y, 0., 0.]))
                    })?,
                );
            }
        }
        // IK has mix, softness, bend, compress and stretch. Transform mixes
        // have four channels. Both still contribute to the animation length.
        for size in [11, 16] {
            for _ in 0..self.count()? {
                self.uint()?;
                self.constraint(&mut anim, size)?;
            }
        }
        for _ in 0..self.count()? {
            self.uint()?;
            for _ in 0..self.count()? {
                let kind = self.byte()?;
                self.constraint(&mut anim, if kind == 2 { 8 } else { 4 })?;
            }
        }
        for _ in 0..self.count()? {
            let skin = self.uint()?;
            for _ in 0..self.count()? {
                let slot = self.uint()?;
                for _ in 0..self.count()? {
                    let name = self.reference()??;
                    anim.add(
                        Target::Deform(skin, slot, name),
                        self.frames(true, |r| {
                            let n = r.count()?;
                            let offset = if n == 0 { 0 } else { r.uint()? };
                            let values = (0..n).map(|_| r.float()).collect::<Option<_>>()?;
                            Some(Value::Deform(offset, values))
                        })?,
                    );
                }
            }
        }
        anim.add(
            Target::Order,
            self.frames(false, |r| {
                let mut offsets = Vec::new();
                for _ in 0..r.count()? {
                    offsets.push((r.uint()?, r.uint()? as i32));
                }
                Some(Value::Order(offsets))
            })?,
        );
        for _ in 0..self.count()? {
            anim.duration = anim.duration.max(self.float()?);
            let event = self.uint()?;
            self.uint()?;
            self.skip(4)?;
            if self.byte()? != 0 {
                self.string()?;
            }
            if *self.audio.get(event)? {
                self.skip(8)?;
            }
        }
        Some(anim)
    }
}
