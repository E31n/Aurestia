//! Convert a deliberately small, local SVG subset to native emblem layers.
//! No XML, external references, styles or scripts reach the renderer.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use au_contracts::home::{Emblem, Layer, LayerMotion, Point};
use au_contracts::theme::Rgba;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

pub const MAX_BYTES: usize = 128 * 1024;

type Attributes = BTreeMap<String, String>;

fn attributes(start: &BytesStart<'_>, supported: &[&str]) -> Option<Attributes> {
    let mut fields = Attributes::new();
    for attr in start.attributes() {
        let attr = attr.ok()?;
        let key = attr.key.into_inner();
        if key == "id" || attr.key.as_namespace_binding().is_some() {
            continue;
        }
        if !supported.contains(&key) {
            return None;
        }
        let value = attr.normalized_value(XmlVersion::Implicit1_0).ok()?;
        fields.insert(key.to_owned(), value.into_owned());
    }
    Some(fields)
}

fn numbers<const N: usize>(s: &str) -> Option<[f32; N]> {
    let mut parts = s.split([',', ' ', '\t', '\n', '\r']).filter(|s| !s.is_empty());
    let mut result = [0.; N];
    for value in &mut result {
        *value = parts.next()?.parse::<f32>().ok().filter(|v| v.is_finite())?;
    }
    parts.next().is_none().then_some(result)
}

// Scale all length arguments into the emblem's 100-unit square. Arc rotation
// and the two one-digit arc flags are dimensionless.
fn path(data: &str, scale: f32) -> Option<String> {
    if !data.is_ascii() || data.len() > 4096 {
        return None;
    }
    let mut out = String::new();
    let mut rest = data.trim_ascii();
    let mut command = ' ';
    let mut index = 0;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_alphabetic() {
            command = c.to_ascii_uppercase();
            if !"MLHVCSQTAZ".contains(command) || (out.is_empty() && command != 'M') {
                return None;
            }
            out.push(c);
            rest = &rest[1..];
            index = 0;
        } else {
            let arc = command == 'A';
            let flag = arc && matches!(index, 3 | 4);
            let len = if flag {
                if !matches!(c, '0' | '1') {
                    return None;
                }
                1
            } else {
                let digits = rest.trim_start_matches(['+', '-']);
                let mut tail = digits.trim_start_matches(|c: char| c.is_ascii_digit());
                if let Some(fraction) = tail.strip_prefix('.') {
                    tail = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
                }
                if tail.starts_with(['e', 'E']) {
                    tail = tail[1..]
                        .trim_start_matches(['+', '-'])
                        .trim_start_matches(|c: char| c.is_ascii_digit());
                }
                rest.len() - tail.len()
            };
            let mut n = rest[..len].parse::<f32>().ok()?;
            if !arc || !matches!(index, 2..=4) {
                n *= scale;
            }
            if !n.is_finite() || n.abs() > 10000. {
                return None;
            }
            write!(out, " {n}").ok()?;
            rest = &rest[len..];
            index = (index + 1) % 7;
        }
        rest = rest.trim_start_matches([',', ' ', '\n', '\t', '\r']);
        if out.len() > 4096 {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

fn layer(fields: &Attributes, scale: f32) -> Option<Layer> {
    let field = |key: &str| fields.get(key).map(String::as_str);
    let (paint, line) = match (field("fill"), field("stroke")) {
        (Some("none"), Some(stroke)) if stroke != "none" => {
            let width = field("stroke-width").unwrap_or("1").parse::<f32>().ok()? * scale;
            if !(0.01..=100.).contains(&width) {
                return None;
            }
            (stroke, Some(width))
        }
        (fill, None | Some("none")) => (fill.unwrap_or("currentColor"), None),
        _ => return None,
    };
    let color = match paint {
        "currentColor" => "ink".to_owned(),
        "white" => "#FFFFFF".to_owned(),
        "black" => "#000000".to_owned(),
        hex if hex.starts_with('#') && hex.len() == 4 && hex[1..].bytes().all(|b| b.is_ascii_hexdigit()) => {
            let mut full = String::from("#");
            for ch in hex[1..].chars() {
                full.push(ch);
                full.push(ch);
            }
            full
        }
        hex if hex.parse::<Rgba>().is_ok() => hex.to_owned(),
        _ => return None,
    };
    let opacity = field("opacity").unwrap_or("1").parse().ok()?;
    if !(0.0..=1.).contains(&opacity) {
        return None;
    }
    Some(Layer {
        path: path(field("d")?, scale)?,
        color,
        line,
        opacity,
        dash: Vec::new(),
        motion: LayerMotion::Still,
        beats: 4.,
        by: 0.,
        pivot: Point { x: 50., y: 50. },
    })
}

fn rotate(start: &BytesStart<'_>, layer: &mut Layer, scale: f32) -> Option<()> {
    let fields = attributes(start, &["attributeName", "type", "from", "to", "dur", "repeatCount"])?;
    if fields.get("attributeName")? != "transform"
        || fields.get("type")? != "rotate"
        || fields.get("repeatCount")? != "indefinite"
        || layer.motion != LayerMotion::Still
    {
        return None;
    }
    let [from, x, y] = numbers::<3>(fields.get("from")?)?;
    let [to, tx, ty] = numbers::<3>(fields.get("to")?)?;
    if from != 0.
        || to.abs() != 360.
        || x != tx
        || y != ty
        || !(0.0..=100.).contains(&(x * scale))
        || !(0.0..=100.).contains(&(y * scale))
    {
        return None;
    }
    // Convert seconds at the lobby's reference tempo of 120 BPM.
    let seconds = fields.get("dur")?.strip_suffix('s')?.parse::<f32>().ok()?;
    if !(0.125..=32.).contains(&seconds) {
        return None;
    }
    layer.motion = LayerMotion::Spin;
    layer.pivot = Point {
        x: x * scale,
        y: y * scale,
    };
    layer.by = to;
    layer.beats = seconds * 2.;
    Some(())
}

/// Convert a square SVG made of paths. The caller must check the resulting
/// layers with the skin resolver, just like an installed widget's sign.
pub fn from_svg(source: &str) -> Option<Emblem> {
    if source.len() > MAX_BYTES {
        return None;
    }
    let mut reader = Reader::from_str(source);
    reader.config_mut().trim_text(true);
    reader.config_mut().expand_empty_elements = true;
    let mut depth = 0usize;
    let mut scale = None;
    let mut defaults = Attributes::new();
    let mut layers = Vec::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(start) => {
                match (depth, start.name().into_inner()) {
                    (0, "svg") if scale.is_none() => {
                        defaults = attributes(
                            &start,
                            &[
                                "viewBox",
                                "width",
                                "height",
                                "version",
                                "fill",
                                "stroke",
                                "stroke-width",
                            ],
                        )?;
                        let [x, y, w, h] = numbers::<4>(defaults.get("viewBox")?)?;
                        if x != 0. || y != 0. || w != h || !(1.0..=16384.).contains(&w) {
                            return None;
                        }
                        scale = Some(100. / w);
                    }
                    (1, "path") if layers.len() < 16 => {
                        let mut fields = defaults.clone();
                        fields.extend(attributes(&start, &["d", "fill", "stroke", "stroke-width", "opacity"])?);
                        layers.push(layer(&fields, scale?)?);
                    }
                    (2, "animateTransform") => rotate(&start, layers.last_mut()?, scale?)?,
                    _ => return None,
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.checked_sub(1)?,
            Event::Decl(_) if scale.is_none() => {}
            Event::Comment(_) => {}
            Event::Eof if depth == 0 && !layers.is_empty() => return Some(Emblem { layers }),
            _ => return None,
        }
    }
}
