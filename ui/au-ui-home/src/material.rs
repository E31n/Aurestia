//! Resolved skin material. The extra SVG is needed only for a bevel or more than two colour stops.

use std::fmt::Write as _;
use std::sync::Arc;

use au_contracts::home::{Corner, Edge};
use au_contracts::theme::Rgba;
use au_theme::skin::{DrawnPaint, DrawnTile, ResolvedSkin, packed_skins};
use au_ui_kit::backdrop::{FrostLevel, frosted};
use au_ui_kit::{Tokens, colour};
use gpui_kit::{
    App, Bounds, BoxShadow, Div, Image, ImageFormat, ObjectFit, ParentElement as _, Pixels, Styled as _,
    StyledImage as _, div, img, linear_color_stop, linear_gradient, px,
};

fn paint(color: Rgba) -> (String, f32) {
    (format!("#{:06x}", color.0 >> 8), (color.0 & 255) as f32 / 255.)
}

fn vector(look: &DrawnTile, bounds: Bounds<Pixels>, unit: f32) -> Arc<Image> {
    let w = bounds.size.width.as_f32().clamp(1.,4096.);
    let h = bounds.size.height.as_f32().clamp(1.,4096.);
    let r = (look.corner_size * unit).clamp(0., w.min(h) / 2.);
    let mut data = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">"#);
    let (fill, opacity) = match &look.fill {
        DrawnPaint::Solid(color) => paint(*color),
        DrawnPaint::Linear { angle, stops } => {
            let (x,y) = angle.to_radians().sin_cos();
            let half = (x.abs()*w + y.abs()*h)/2.;
            let (dx,dy) = (x*half,-y*half);
            let _ = write!(data, r#"<defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">"#,
                w/2.-dx,h/2.-dy,w/2.+dx,h/2.+dy);
            for stop in stops {
                let (color,alpha) = paint(stop.color);
                let _ = write!(data,r#"<stop offset="{}" stop-color="{color}" stop-opacity="{alpha}"/>"#,stop.at);
            }
            data.push_str("</linearGradient></defs>");
            ("url(#g)".into(),1.)
        }
    };
    if look.corner == Corner::Cut {
        let (right,bottom) = (w-r,h-r);
        let _ = write!(data,r#"<path d="M{r} 0H{right}L{w} {r}V{bottom}L{right} {h}H{r}L0 {bottom}V{r}Z" "#);
    } else {
        let radius = if look.corner == Corner::Round { r } else { 0. };
        let _ = write!(data,r#"<rect width="{w}" height="{h}" rx="{radius}" "#);
    }
    if let Some(border) = &look.border {
        let (color,alpha) = paint(border.color);
        let _ = write!(data,r#"stroke="{color}" stroke-opacity="{alpha}" stroke-width="{}" "#,border.width*unit*2.);
    }
    let _ = write!(data,r#"fill="{fill}" fill-opacity="{opacity}"/></svg>"#);
    Arc::new(Image::from_bytes(ImageFormat::Svg, data.into_bytes()))
}

pub(crate) fn surface(look: &DrawnTile, bounds: Bounds<Pixels>, unit: f32, folder: Option<&str>, cx: &App) -> Div {
    let radius = px(if look.corner == Corner::Round { look.corner_size*unit } else { 0. });
    let mut base = div().absolute().inset_0().rounded(radius);
    if look.shadow > 0. {
        let depth = px(look.shadow*unit);
        let mut shadow = BoxShadow::new(px(0.),depth,Tokens::get(cx).scrim);
        shadow.blur_radius = depth*2.;
        base = base.shadow(vec![shadow]);
    }
    if look.frosted {
        base = base.child(frosted(FrostLevel::Sheet).rounded(radius));
    }
    let mut face = div().absolute().inset_0().rounded(radius);
    let native = look.corner != Corner::Cut && !matches!(&look.fill, DrawnPaint::Linear { stops,.. } if stops.len() != 2);
    if native {
        face = match &look.fill {
            DrawnPaint::Solid(color) => face.bg(colour(*color)),
            DrawnPaint::Linear { angle, stops } => face.bg(linear_gradient(*angle,
                linear_color_stop(colour(stops[0].color),stops[0].at),
                linear_color_stop(colour(stops[1].color),stops[1].at))),
        };
        if let Some(edge) = &look.border {
            face = face.border(px(edge.width*unit)).border_color(colour(edge.color));
        }
    } else {
        face = face.child(img(vector(look,bounds,unit)).size_full().object_fit(ObjectFit::Fill));
    }
    base = base.child(face);
    if let Some(texture) = &look.texture
        && let Some(bytes) = folder.and_then(|dir| packed_skins().iter().find(|s| s.folder == dir))
            .and_then(|skin| skin.file(&texture.file))
    {
        let format = match texture.file.rsplit('.').next() {
            Some("jpg" | "jpeg") => ImageFormat::Jpeg,
            Some("webp") => ImageFormat::Webp,
            _ => ImageFormat::Png,
        };
        let picture = Arc::new(Image::from_bytes(format,bytes.to_vec()));
        base = base.child(img(picture).absolute().inset_0().size_full().object_fit(ObjectFit::Cover)
            .rounded(radius).opacity(texture.opacity));
    }
    base
}

pub(crate) fn bar(skin: &ResolvedSkin, look: &DrawnTile, unit: f32) -> Option<Div> {
    let over = px(-skin.bar.overhang * unit);
    let thickness = px(skin.bar.thickness * unit);
    let line = div().absolute().bg(colour(look.accent));
    Some(match skin.bar.edge {
        Edge::Top => line.left(over).right(over).top_0().h(thickness),
        Edge::Bottom => line.left(over).right(over).bottom_0().h(thickness),
        Edge::Left => line.top(over).bottom(over).left_0().w(thickness),
        Edge::Right => line.top(over).bottom(over).right_0().w(thickness),
        _ => return None,
    })
}
