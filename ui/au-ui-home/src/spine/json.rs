use super::*;
use serde_json::Value as J;

fn num(v: &J) -> f32 {
    v.as_f64().unwrap_or(0.) as f32
}
fn one(v: &J) -> f32 {
    v.as_f64().unwrap_or(1.) as f32
}
fn name(v: &J) -> Option<Name> {
    v.as_str().map(Name::from)
}
fn color(v: &J) -> Color {
    v.as_str()
        .filter(|s| s.len() == 8)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .map_or(WHITE, |c| c.to_be_bytes().map(|n| n as f32 / 255.))
}
fn map(v: &J) -> impl Iterator<Item = (&String, &J)> {
    v.as_object().into_iter().flatten()
}
fn list(v: &J) -> impl Iterator<Item = &J> {
    v.as_array().into_iter().flatten()
}

pub(super) fn parse(bytes: &[u8]) -> Option<Rig> {
    let doc: J = serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)).ok()?;
    if !doc["skeleton"]["spine"].as_str()?.starts_with("3.8.") {
        return None;
    }
    let mut rig = Rig::default();
    let mut bones = HashMap::new();
    let mut slots = HashMap::new();
    for b in list(&doc["bones"]) {
        let parent = match b["parent"].as_str() {
            Some(s) => Some(*bones.get(s)?),
            None => None,
        };
        if rig.bones.len() >= 8192 {
            return None;
        }
        rig.bone_names.push(b["name"].as_str()?.into());
        bones.insert(b["name"].as_str()?, rig.bones.len());
        rig.bones.push(Bone {
            parent,
            pos: [num(&b["x"]), num(&b["y"])],
            rotation: num(&b["rotation"]),
            scale: [one(&b["scaleX"]), one(&b["scaleY"])],
            shear: [num(&b["shearX"]), num(&b["shearY"])],
            inherit: match b["transform"].as_str() {
                Some("onlyTranslation") => 1,
                Some("noRotationOrReflection") => 2,
                Some("noScale") => 3,
                Some("noScaleOrReflection") => 4,
                _ => 0,
            },
        });
    }
    for s in list(&doc["slots"]) {
        if rig.slots.len() >= 8192 {
            return None;
        }
        rig.slot_names.push(s["name"].as_str()?.into());
        slots.insert(s["name"].as_str()?, rig.slots.len());
        rig.slots.push(Slot {
            bone: *bones.get(s["bone"].as_str()?)?,
            name: name(&s["attachment"]),
            color: color(&s["color"]),
            blend: match s["blend"].as_str() {
                Some("additive") => 1,
                Some("multiply") => 2,
                Some("screen") => 3,
                _ => 0,
            },
        });
    }
    let skins = &doc["skins"];
    for (skin, parts) in map(skins)
        .map(|(n, v)| (n.as_str(), v))
        .chain(list(skins).filter_map(|s| Some((s["name"].as_str()?, &s["attachments"]))))
    {
        if rig.skins.len() >= 256 {
            return None;
        }
        let mut data = Skin::new();
        for (slot, attachments) in map(parts) {
            let Some(&i) = slots.get(slot.as_str()) else { continue };
            for (key, p) in map(attachments) {
                if let Some(part) = part(key, p, &slots) {
                    data.entry(i).or_default().insert(Name::from(key.as_str()), part);
                }
            }
        }
        rig.skins.push((skin.into(), data));
    }
    rig.skins.sort_by_key(|(s, _)| s.as_ref() != "default");
    for (key, a) in map(&doc["animations"]) {
        let mut anim = Animation {
            name: key.as_str().into(),
            duration: 0.,
            tracks: Vec::new(),
        };
        for (bone, timelines) in map(&a["bones"]) {
            let Some(&i) = bones.get(bone.as_str()) else { continue };
            for (kind, frames) in map(timelines) {
                let kind = match kind.as_str() {
                    "rotate" => 0,
                    "translate" => 1,
                    "scale" => 2,
                    "shear" => 3,
                    _ => continue,
                };
                anim.add(
                    Target::Bone(i, kind),
                    keys(frames, |f| {
                        let mut v = [0.; 4];
                        match kind {
                            0 => v[0] = num(&f["angle"]),
                            2 => {
                                v[0] = one(&f["x"]);
                                v[1] = one(&f["y"]);
                            }
                            _ => {
                                v[0] = num(&f["x"]);
                                v[1] = num(&f["y"]);
                            }
                        }
                        Value::Numbers(v)
                    }),
                );
            }
        }
        for (slot, timelines) in map(&a["slots"]) {
            let Some(&i) = slots.get(slot.as_str()) else { continue };
            anim.add(
                Target::Attachment(i),
                keys(&timelines["attachment"], |f| Value::Attachment(name(&f["name"]))),
            );
            for (kind, field) in [("color", "color"), ("twoColor", "light")] {
                anim.add(
                    Target::Color(i),
                    keys(&timelines[kind], |f| Value::Numbers(color(&f[field]))),
                );
            }
        }
        for (skin, changes) in map(&a["deform"]) {
            let Some(s) = rig.skins.iter().position(|(n, _)| n.as_ref() == skin) else {
                continue;
            };
            for (slot, shapes) in map(changes) {
                let Some(&i) = slots.get(slot.as_str()) else { continue };
                for (part, frames) in map(shapes) {
                    anim.add(
                        Target::Deform(s, i, part.as_str().into()),
                        keys(frames, |f| {
                            Value::Deform(
                                f["offset"].as_u64().unwrap_or(0) as usize,
                                list(&f["vertices"]).map(num).collect(),
                            )
                        }),
                    );
                }
            }
        }
        let order = a.get("drawOrder").unwrap_or(&a["draworder"]);
        anim.add(
            Target::Order,
            keys(order, |f| {
                Value::Order(
                    list(&f["offsets"])
                        .filter_map(|o| Some((*slots.get(o["slot"].as_str()?)?, o["offset"].as_i64()? as i32)))
                        .collect(),
                )
            }),
        );
        for event in list(&a["events"]) {
            anim.duration = anim.duration.max(num(&event["time"]));
        }
        rig.animations.push(anim);
    }
    (!rig.bones.is_empty() && !rig.slots.is_empty()).then_some(rig)
}

fn keys(frames: &J, value: impl Fn(&J) -> Value) -> Vec<Key> {
    list(frames)
        .map(|f| {
            let c = &f["curve"];
            let curve = if c == "stepped" {
                Curve::Stepped
            } else if c.is_number() {
                Curve::Bezier([num(c), num(&f["c2"]), one(&f["c3"]), one(&f["c4"])])
            } else if c.is_array() {
                Curve::Bezier(std::array::from_fn(|i| num(&c[i])))
            } else {
                Curve::Linear
            };
            Key {
                time: num(&f["time"]),
                curve,
                value: value(f),
            }
        })
        .collect()
}

fn part(key: &str, p: &J, slots: &HashMap<&str, usize>) -> Option<Part> {
    let path = name(&p["path"])
        .or_else(|| name(&p["name"]))
        .unwrap_or_else(|| key.into());
    let shape = match p["type"].as_str().unwrap_or("region") {
        "region" => Shape::Quad {
            pos: [num(&p["x"]), num(&p["y"])],
            rotation: num(&p["rotation"]),
            scale: [one(&p["scaleX"]), one(&p["scaleY"])],
            size: [num(&p["width"]), num(&p["height"])],
        },
        "linkedmesh" | "mesh" if p["parent"].is_string() => Shape::Link {
            skin: name(&p["skin"]).unwrap_or_else(|| "default".into()),
            parent: name(&p["parent"])?,
            deform: p["deform"].as_bool().unwrap_or(true),
        },
        "mesh" => {
            let raw = p["uvs"].as_array()?;
            let uv: Vec<_> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| [num(&p[0]), num(&p[1])])
                .collect();
            let triangles = list(&p["triangles"])
                .map(|v| u16::try_from(v.as_u64()?).ok())
                .collect::<Option<_>>()?;
            Shape::Mesh {
                vertices: vertices(uv.len(), &p["vertices"])?,
                uv,
                triangles,
            }
        }
        "clipping" => Shape::Clip {
            end: p["end"]
                .as_str()
                .and_then(|s| slots.get(s))
                .copied()
                .unwrap_or(usize::MAX),
            vertices: vertices(p["vertexCount"].as_u64()? as usize, &p["vertices"])?,
        },
        _ => return None,
    };
    Some(Part {
        path,
        color: color(&p["color"]),
        shape,
    })
}

fn vertices(count: usize, v: &J) -> Option<Vertices> {
    if count > 65535 {
        return None;
    }
    let data = v.as_array()?;
    let weighted = data.len() != count * 2;
    let mut data = data.iter();
    let mut vertices = Vec::new();
    for _ in 0..count {
        let mut weights = Vec::new();
        let n = if weighted { data.next()?.as_u64()? } else { 1 };
        for _ in 0..n {
            let bone = if weighted {
                Some(data.next()?.as_u64()? as usize)
            } else {
                None
            };
            let pos = [num(data.next()?), num(data.next()?)];
            let amount = if weighted { num(data.next()?) } else { 1. };
            weights.push(Weight { bone, pos, amount });
        }
        vertices.push(weights);
    }
    data.next().is_none().then_some(vertices)
}
