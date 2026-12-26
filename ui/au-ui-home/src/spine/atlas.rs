use super::pack::extension;
use super::sheet::{Page, Sheet};
use super::*;
use std::path::{Component, Path};

pub(super) type Regions = HashMap<String, Region>;

pub(super) struct Atlas {
    pub pages: Vec<Sheet>,
    pub regions: Regions,
}

#[derive(Default)]
pub(super) struct Region {
    pub page: usize,
    pub xy: Point,
    pub size: Point,
    pub original: Point,
    pub offset: Point,
    pub rotate: u16,
    pub stride: f32,
    index: i32,
}

impl Region {
    pub(super) fn full(page: usize, size: Point) -> Self {
        Self {
            page,
            size,
            original: size,
            stride: 1.,
            ..Self::default()
        }
    }

    // Positions in the trimmed, upright texture, measured from its top left.
    pub fn uv(&self, [u, v]: Point) -> Point {
        let [w, h] = self.size;
        let [x, y] = self.xy;
        match self.rotate {
            90 => [x + v * h, y + (1. - u) * w],
            180 => [x + (1. - u) * w, y + (1. - v) * h],
            270 => [x + (1. - v) * h, y + u * w],
            _ => [x + u * w, y + v * h],
        }
    }

    pub fn packed(&self) -> Point {
        if matches!(self.rotate, 90 | 270) {
            [self.size[1], self.size[0]]
        } else {
            self.size
        }
    }

    pub fn mesh_uv(&self, [u, v]: Point) -> Point {
        self.uv([
            (u * self.original[0] - self.offset[0]) / self.size[0],
            1. - ((1. - v) * self.original[1] - self.offset[1]) / self.size[1],
        ])
    }
}

fn pair(value: &str) -> Option<Point> {
    let (x, y) = value.split_once(',')?;
    Some([
        x.trim().parse::<u32>().ok()? as f32,
        y.trim().parse::<u32>().ok()? as f32,
    ])
}

impl Atlas {
    pub(super) fn restore_pixels(&mut self) -> Option<()> {
        for page in &mut self.pages {
            page.use_cpu()?;
        }
        Some(())
    }

    pub fn parse(
        text: &str,
        default_pma: bool,
        mut load: impl FnMut(&str, usize, bool) -> Option<Page>,
    ) -> Option<Self> {
        let mut pages = Vec::new();
        let mut regions: HashMap<String, Region> = HashMap::new();
        let mut remaining = 32usize << 20;
        let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim).peekable();
        while let Some(name) = lines.next() {
            if name.is_empty() {
                continue;
            }
            let path = Path::new(name);
            if pages.len() >= 16
                || !(extension(path, "png") || extension(path, "webp"))
                || name.contains([':', '\\'])
                || !path.components().all(|c| matches!(c, Component::Normal(_)))
            {
                return None;
            }
            let mut pma = default_pma;
            while let Some(line) = lines.next_if(|line| line.contains(':')) {
                let (key, value) = line.split_once(':')?;
                if key == "pma" {
                    pma = value.trim() == "true";
                }
            }
            let (image, [width, height], stride) = load(name, remaining, pma)?;
            remaining = remaining.checked_sub(image.pixels()?.len())?;
            while let Some(name) = lines.next_if(|line| !line.is_empty()) {
                let mut r = Region {
                    page: pages.len(),
                    stride: stride as f32,
                    index: -1,
                    ..Region::default()
                };
                while let Some(line) = lines.next_if(|line| line.contains(':')) {
                    let (key, value) = line.split_once(':')?;
                    let value = value.trim();
                    match key {
                        "rotate" => {
                            r.rotate = match value {
                                "false" | "0" => 0,
                                "true" | "90" => 90,
                                "180" => 180,
                                "270" => 270,
                                _ => return None,
                            };
                        }
                        "xy" => r.xy = pair(value)?,
                        "size" => r.size = pair(value)?,
                        "orig" => r.original = pair(value)?,
                        "offset" => r.offset = pair(value)?,
                        "index" => r.index = value.parse().ok()?,
                        _ => {}
                    }
                }
                if r.original == [0., 0.] {
                    r.original = r.size;
                }
                let [w, h] = r.packed();
                if w < 1.
                    || h < 1.
                    || r.original.contains(&0.)
                    || r.xy[0] + w > width as f32
                    || r.xy[1] + h > height as f32
                {
                    return None;
                }
                // Sequence frames may share a name. Use the first index for
                // ordinary attachments referencing the unsuffixed region.
                if regions.get(name).is_none_or(|old| r.index < old.index) {
                    regions.insert(name.to_owned(), r);
                }
            }
            pages.push(image);
        }
        (!regions.is_empty()).then_some(Self { pages, regions })
    }
}
