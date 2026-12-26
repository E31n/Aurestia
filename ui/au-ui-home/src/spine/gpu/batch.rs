use super::*;

pub(super) struct Command {
    pub pages: [usize; 7],
    pub material: u32,
    pub clip: Option<std::ops::Range<u32>>,
    pub mode: usize,
    pub range: std::ops::Range<u32>,
}

#[derive(Default)]
pub(super) struct Batch {
    pub vertices: Vec<[f32; 12]>,
    pub params: Vec<[[f32; 4]; 20]>,
    pub commands: Vec<Command>,
}

impl Batch {
    pub fn prepare(&mut self, atlas: &Atlas, draw: &[Draw<'_>], bounds: Bounds, height: u32) -> Option<Extent3d> {
        self.vertices.clear();
        self.commands.clear();
        self.params.clear();
        self.params.push([[0.; 4]; 20]);
        let (w, h, scale) = bounds.frame_size(height)?;
        let [left, bottom] = bounds.min;
        let mut budget = 96_000_000usize;
        let mut mask = None;
        for (i, d) in draw.iter().enumerate() {
            // An even-odd triangle fan works for concave masks too. The render
            // pass toggles the same fan again to clear it at the end slot.
            if d.region.is_none() {
                let start = self.vertices.len() as u32;
                for pair in d.points.iter().skip(1).zip(d.points.iter().skip(2)) {
                    if self.vertices.len() >= 500_000 {
                        return None;
                    }
                    for &[x, y] in [&d.points[0], pair.0, pair.1] {
                        let mut vertex = [0.; 12];
                        vertex[0] = ((x - left) * scale + 1.) * 2. / w as f32 - 1.;
                        vertex[1] = ((y - bottom) * scale + 1.) * 2. / h as f32 - 1.;
                        self.vertices.push(vertex);
                    }
                }
                mask = Some((i, start..self.vertices.len() as u32));
                continue;
            }
            if d.color[3] <= 0. {
                continue;
            }
            let Some(region) = d.region else { continue };
            let mode = usize::from(d.blend);
            let clip = mask
                .as_ref()
                .filter(|(i, _)| Some(*i) == d.clip)
                .map(|(_, range)| range.clone());
            let (width, height) = atlas.pages.get(region.page)?.dimensions();
            let sx = 1. / (region.stride * width as f32);
            let sy = 1. / (region.stride * height as f32);
            let mut pages = [region.page; 7];
            let mut material = 0;
            if let Some(fx) = &d.material {
                pages = fx.pages;
                material = self.params.len() as u32;
                if material >= 4096 {
                    return None;
                }
                self.params.push(fx.params);
            }
            let [x, y] = region.xy;
            let [rw, rh] = region.packed();
            let start = self.vertices.len() as u32;
            for tri in d.triangles.as_chunks::<3>().0 {
                let mut low = [f32::INFINITY; 2];
                let mut high = [f32::NEG_INFINITY; 2];
                for &idx in tri {
                    let [px, py] = *d.points.get(idx as usize)?;
                    let [u, v] = *d.uv.get(idx as usize)?;
                    let pos = [(px - left) * scale + 1., (py - bottom) * scale + 1.];
                    for n in 0..2 {
                        low[n] = low[n].min(pos[n]);
                        high[n] = high[n].max(pos[n]);
                    }
                    let tint = d.colors.get(idx as usize).copied().unwrap_or(super::super::WHITE);
                    let [r, g, b, a]: [f32; 4] = std::array::from_fn(|i| d.color[i] * tint[i]);
                    let (u, v) = if material == 0 { (u * sx, v * sy) } else { (u, v) };
                    self.vertices.push([
                        pos[0] * 2. / w as f32 - 1.,
                        pos[1] * 2. / h as f32 - 1.,
                        u,
                        v,
                        r,
                        g,
                        b,
                        a,
                        (x + 0.5) * sx,
                        (y + 0.5) * sy,
                        (x + rw - 0.5) * sx,
                        (y + rh - 0.5) * sy,
                    ]);
                }
                let span =
                    |i: usize, extent: u32| (high[i].min(extent as f32) - low[i].max(0.)).ceil().max(0.) as usize;
                if self.vertices.len() > 500_000 {
                    return None;
                }
                budget = budget.checked_sub(span(0, w) * span(1, h))?;
            }
            let end = self.vertices.len() as u32;
            if start == end {
                continue;
            }
            if let Some(prev) = self.commands.last_mut()
                && prev.pages == pages
                && prev.material == material
                && prev.mode == mode
                && prev.clip == clip
                && prev.range.end == start
            {
                prev.range.end = end;
            } else {
                self.commands.push(Command {
                    pages,
                    material,
                    clip,
                    mode,
                    range: start..end,
                });
            }
        }
        Some(Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        })
    }
}
