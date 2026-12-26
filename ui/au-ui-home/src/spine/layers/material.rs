use super::*;

// The same layout is read by skin.wgsl. Maps are main, two flows, flow weight,
// two dissolves, then ramp. Missing maps bind the main page and have wrap -1.
pub(in crate::spine) struct Material {
    pub pages: [usize; 7],
    pub params: [Color; 20],
}

pub(super) fn draw<'a>(node: &J, pages: &'a [Page], seconds: f32, animated: &[f32]) -> Option<Draw<'a>> {
    let page = pages.get(index(&node["texture"])?)?;
    let shader = &node["shader"];
    let flow = &shader["distort"];
    let maps = [
        &shader["main"],
        &flow["maps"][0],
        &flow["maps"][1],
        &flow["weight"],
        &shader["dissolve"][0],
        &shader["dissolve"][1],
        &shader["ramp"],
    ];
    let mut ids = [page.region.page; 7];
    let mut p = [[0.; 4]; 20];
    for (i, &map) in maps.iter().enumerate() {
        let tex = if i == 0 {
            Some(page)
        } else {
            index(&map["texture"]).and_then(|id| pages.get(id))
        };
        p[7 + i / 4][i % 4] = tex.map_or(-1., |t| t.wrap);
        let Some(tex) = tex else { continue };
        ids[i] = tex.region.page;
        p[i] = vector(&map["st"], [1., 1., 0., 0.]);
        let speed = vector(&map["speed"], [0.; 2]);
        let scroll = vector(&map["scroll"], [0.; 2]);
        for axis in 0..2 {
            p[i][2 + axis] += (speed[axis] * seconds).rem_euclid(1.) + scroll[axis] * seconds;
        }
        if i == 1 || i == 2 {
            let [x, y] = vector(&map["anchor"], [0.; 2]);
            let [u, v] = vector(&map["intensity"], [0.; 2]);
            p[8 + i] = [x, y, u, v];
        }
        if i == 4 || i == 5 {
            p[7 + i] = [
                num(&map["amount"], 0.),
                num(&map["border"], 1.),
                f32::from(map["by"] == "vertexAlpha"),
                f32::from(map["fract"] == true),
            ];
        }
    }
    let [x, y] = vector(&flow["constant"], [0.; 2]);
    p[13] = [x, y, num(&flow["main"], 0.), num(&flow["dissolve"], 0.)];
    let blend = node["blend"].as_str().unwrap_or_default();
    p[14] = [
        f32::from(shader.is_object()),
        f32::from(flow["space"] == "raw"),
        f32::from(maps[0]["fract"] == true),
        f32::from(blend.ends_with("premultiplied")),
    ];
    let mut cursor = 0;
    for key in list(&shader["animated"]) {
        let Some(name) = key.as_str() else { break };
        let Some(&value) = animated.get(cursor) else { break };
        let i = usize::from(name.starts_with("dissolve.1."));
        if name.starts_with("dissolve.") {
            if name.ends_with(".amount") {
                p[11 + i][0] = value;
            }
            if name.ends_with(".border") {
                p[11 + i][1] = value;
            }
            if name.ends_with(".st")
                && let Some(st) = animated.get(cursor..cursor + 4)
            {
                p[4 + i].copy_from_slice(st);
            }
        }
        cursor += if name.ends_with(".st") { 4 } else { 1 };
    }
    Some(Draw {
        slot: 0,
        points: Vec::new(),
        uv: Vec::new(),
        triangles: &[],
        region: Some(&page.region),
        color: vector(&node["color"], WHITE),
        colors: &[],
        clip: None,
        blend: u8::from(blend.starts_with("add")),
        material: Some(Box::new(Material { pages: ids, params: p })),
    })
}

impl Material {
    // Software rendering retains the moving main texture without the GPU's
    // extra flow, ramp and dissolve samples per pixel.
    pub(in crate::spine) fn coord(&self, uv: Point, size: Point) -> Point {
        let p = &self.params;
        std::array::from_fn(|i| {
            let x = uv[i] * p[0][i] + p[0][i + 2];
            let mode = (p[7][0] as u32 >> (i * 2)) & 3;
            let x = match mode {
                1 => x.rem_euclid(1.),
                2 => 1. - (x.rem_euclid(2.) - 1.).abs(),
                _ => x,
            };
            size[i] * if i == 1 && p[14][0] > 0. { 1. - x } else { x }
        })
    }
}
