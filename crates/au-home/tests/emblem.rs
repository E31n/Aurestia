#![cfg(test)]

use au_contracts::home::LayerMotion;
use au_home::emblem::{MAX_BYTES, from_svg};

#[test]
fn convert_paths_and_rotation_to_native_layers() {
    let sign = from_svg(
        r##"<svg viewBox="0 0 20 20" fill="none" stroke="#fa0">
        <path d="M1 2L3 4Z" stroke-width="2"/>
        <path d="M10 1A9 9 0 0119 10">
          <animateTransform attributeName="transform" type="rotate" from="0 10 10"
            to="360 10 10" dur="3s" repeatCount="indefinite"/>
        </path>
    </svg>"##,
    )
    .expect("two paths");
    assert_eq!(sign.layers.len(), 2);
    let first = &sign.layers[0];
    assert_eq!(first.color, "#ffaa00");
    assert_eq!(first.path, "M 5 10L 15 20Z");
    assert_eq!(first.line, Some(10.));
    assert_eq!(first.motion, LayerMotion::Still);
    let spin = &sign.layers[1];
    assert_eq!(spin.path, "M 50 5A 45 45 0 0 1 95 50");
    assert_eq!(spin.motion, LayerMotion::Spin);
    assert_eq!((spin.pivot.x, spin.pivot.y, spin.by, spin.beats), (50., 50., 360., 6.));
}

#[test]
fn do_not_keep_partial_or_external_pictures() {
    let path = r#"<path d="M0 0H100V100Z"/>"#;
    for extra in [
        "<image/>",
        "<script/>",
        "<g/>",
        r#"<path d="M1 1" fill="url(x)"/>"#,
        r#"<path d="M0 0" onload="x"/>"#,
        "<path>",
    ] {
        let svg = format!(r#"<svg viewBox="0 0 100 100">{path}{extra}</svg>"#);
        assert!(from_svg(&svg).is_none(), "{extra}");
    }
    assert!(from_svg(&format!(r#"<svg viewBox="0 0 100 100">{}</svg>"#, path.repeat(17))).is_none());
    assert!(from_svg(&" ".repeat(MAX_BYTES + 1)).is_none());
}
