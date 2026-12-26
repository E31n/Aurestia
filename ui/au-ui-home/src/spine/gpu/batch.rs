use super::*;

pub(super) struct Command {
    pub page: usize,
    pub clip: Option<std::ops::Range<u32>>,
    pub mode: usize,
    pub range: std::ops::Range<u32>,
}

#[derive(Default)]
pub(super) struct Batch {
    pub vertices: Vec<[f32; 12]>,
    pub commands: Vec<Command>,
}

impl Batch {
    pub fn prepare(&mut self, atlas: &Atlas, draw: &[Draw<'_>], bounds: Bounds, height: u32) -> Option<Extent3d> {
        self.vertices.clear();
        self.commands.clear();
        if !bounds.valid() {
            return None;
        }
        let [left, bottom] = bounds.min;
        let width = bounds.max[0] - left;
        let tall = bounds.max[1] - bottom;
        // Limit both long edges and total pixels, including on a high-DPI screen.
        let scale = ((height.clamp(4, 2048) - 2) as f32 / tall)
            .min(2046. / width)
            .min((2_000_000. / (width * tall)).sqrt());
        if !scale.is_finite() || scale <= 0. {
            return None;
        }
        let w = (width * scale).ceil() as u32 + 2;
        let h = (tall * scale).ceil() as u32 + 2;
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
            let page = atlas.pages.get(region.page)?;
            let sx = 1. / (region.stride * page.width() as f32);
            let sy = 1. / (region.stride * page.height() as f32);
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
                    let [r, g, b, a] = d.color;
                    self.vertices.push([
                        pos[0] * 2. / w as f32 - 1.,
                        pos[1] * 2. / h as f32 - 1.,
                        u * sx,
                        v * sy,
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
                let span = |i: usize| (high[i] - low[i]).ceil().clamp(1., 2048.) as usize;
                budget = budget.checked_sub(span(0) * span(1))?;
            }
            let end = self.vertices.len() as u32;
            if start == end {
                continue;
            }
            if let Some(prev) = self.commands.last_mut()
                && prev.page == region.page
                && prev.mode == mode
                && prev.clip == clip
                && prev.range.end == start
            {
                prev.range.end = end;
            } else {
                self.commands.push(Command {
                    page: region.page,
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
