//! Skin files, recovery, and the exact drawing data handed to both front ends.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::path::Path;

use au_contracts::home::{ArtRef, Corner, Emblem, FontRef, LayerMotion, Paint, Point, Stroke, TileStyle, Variant};
use au_contracts::theme::{Rgba, ThemeTokens};
use au_theme::palette::{BRAND_SEED, Rgb};
use au_theme::skin::{DrawnPaint, DrawnStroke, ResolvedSkin, Skin, SkinIo, builtin_skins, open, readable_skins};
use au_theme::tokens::{ResolvedMode, contrast_ratio, tokens};
use serde_json::{Value, json};

fn theme() -> ThemeTokens {
    tokens(BRAND_SEED, ResolvedMode::Dark, 0)
}

fn plain() -> Value {
    json!({"id":"user.test","name":"Test","looks":{"tile":{"fill":"#101010","ink":"#EEEEEE","inkMuted":"#CCCCCC"}}})
}

#[test]
fn every_packed_skin_can_be_read_whatever_is_wrong_with_another() {
    let (skins, _) = readable_skins();
    assert_eq!(skins.len(), au_theme::skin::packed_skins().len());
}

#[test]
fn signal_loads_and_passes_contrast() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/skins/signal");
    let read = Skin::load_with_notes(dir).expect("read Signal");
    assert!(read.notes.is_empty(), "{:?}", read.notes);
    assert!(read.copy_on_edit);
    let skin = read.skin;
    assert_eq!(skin.id, "aurestia.signal");
    assert_eq!(skin.looks.len(), 9);
    assert!(builtin_skins().expect("packed skins").contains(&skin));
    assert!(skin.emblems.is_empty(), "widgets keep the signs they come with");
    assert_eq!(
        skin.icon.watermark, 0.0,
        "and show them only where they planned a place"
    );
    let resolved = ResolvedSkin::new(&skin, &theme());
    for &variant in skin.looks.keys() {
        let tile = resolved.tile(&TileStyle {
            variant,
            ..TileStyle::default()
        });
        assert!(tile.warnings.is_empty(), "{variant:?} {:?}", tile.warnings);
    }
    let copy = tempfile::tempdir().expect("folder");
    skin.save(copy.path()).expect("save a copy");
    assert_eq!(Skin::load(copy.path()).expect("reload"), skin);
}

#[test]
fn tile_style_overrides_the_skin() {
    let skin = open(plain()).expect("valid").skin;
    let resolved = ResolvedSkin::new(&skin, &theme());
    let base = resolved.tile(&TileStyle::default());
    assert_eq!(base, resolved.looks[&Variant::Tile]);
    macro_rules! check {
        ($field:ident, $input:expr, $expected:expr) => {{
            let style = TileStyle {
                $field: Some($input),
                ..TileStyle::default()
            };
            let mut expected = base.clone();
            expected.$field = $expected;
            assert_ne!(base, expected);
            assert_eq!(resolved.tile(&style), expected, "{}", stringify!($field));
        }};
    }
    check!(
        fill,
        Paint::Solid("#000000".into()),
        DrawnPaint::Solid(Rgba(0x000000ff))
    );
    check!(picture, ArtRef::Cover, Some(ArtRef::Cover));
    check!(ink, "#FFFFFF".into(), Rgba(0xffffffff));
    check!(accent, "#FFFF00".into(), Rgba(0xffff00ff));
    check!(
        border,
        Stroke {
            color: "#FACE00".into(),
            width: 0.2
        },
        Some(DrawnStroke {
            color: Rgba(0xface00ff),
            width: 0.2
        })
    );
    check!(corner, Corner::Cut, Corner::Cut);
    check!(corner_size, 3.0, 3.0);
    check!(shadow, 2.0, 2.0);
    check!(frosted, true, true);
    check!(opacity, 0.7, 0.7);
    check!(pad, 2.5, 2.5);
    let font = FontRef {
        weight: 700,
        ..FontRef::default()
    };
    check!(font, font.clone(), font);
    check!(text_scale, 1.25, 1.25);
    check!(mirror, true, true);
    let lean = [Point { x: 0.5, y: -1.0 }; 4];
    let style = TileStyle {
        lean: Some(lean),
        ..TileStyle::default()
    };
    assert_eq!(resolved.tile(&style).lean, Some(lean));
}

#[test]
fn shapes_and_cutouts_are_read_and_checked() {
    let mut doc = plain();
    let tile = &mut doc["looks"]["tile"];
    tile["corner"] = json!("torn");
    tile["lean"] = json!([[0, -1], [0, 1], [0, 1], [0, -1]]);
    tile["glow"] = json!({"color":"accent","width":1.5});
    tile["cutout"] = json!(true);
    doc["fonts"] = json!({"label":{"family":"Typewriter","weight":400},"labelScale":1.2});
    doc["ornaments"] = json!({"tile":[{"at":{"x":"left","y":"top"},"size":[1,1],"layers":[{"path":"M1 2L3 4"}]}]});
    doc["cutout"] = json!({"thread":{"color":"#FF0000","width":0.05},"pins":true,"pieces":[
        {"ink":"#111111","fill":"#FFFFFF","turn":-4,"scale":1.2},
        {"ink":"#FFFFFF","rise":0.1},
        {"ink":"#EEEEEE","fill":"#222222","shade":"accent"}]});
    let skin = open(doc.clone()).expect("valid").skin;
    let resolved = ResolvedSkin::new(&skin, &theme());
    let drawn = resolved.tile(&TileStyle::default());
    assert_eq!(drawn.corner, Corner::Torn);
    assert_eq!(drawn.lean, skin.looks[&Variant::Tile].lean);
    assert_eq!(drawn.ornaments[0].lean, drawn.lean, "ornaments follow the edges");
    assert_eq!(drawn.glow.expect("light").color, theme().accent);
    let cut = resolved.cutout.expect("pieces");
    let places: Vec<_> = (0..6).map(|letter| cut.place(letter)).collect();
    assert_eq!(
        places,
        [0, 1, 2, 1, 2, 1],
        "the first scrap is only for the first letter"
    );

    for (at, value, path) in [
        (
            "/looks/tile/lean",
            json!([[0, 0], [0, 0], [9, 0], [0, 0]]),
            "looks.tile.lean",
        ),
        ("/looks/tile/glow/width", json!(-1), "looks.tile.glow.width"),
        ("/fonts/labelScale", json!(5), "fonts.labelScale"),
        ("/cutout/pieces", json!([]), "cutout.pieces"),
        ("/cutout/pieces/0/ink", json!("#CCCCCC"), "cutout.pieces[0].ink"),
        ("/cutout/pieces/1/ink", json!("#333333"), "cutout.pieces[1].ink"),
        ("/cutout/pieces/1/rise", json!(2), "cutout.pieces[1]"),
        ("/cutout/thread/width", json!(3), "cutout.thread.width"),
    ] {
        let mut wrong = doc.clone();
        *wrong.pointer_mut(at).expect("a field") = value;
        let errors = open(wrong).expect_err(path);
        assert!(errors.iter().any(|p| p.path == path), "{path}: {errors:?}");
    }
    doc.as_object_mut().expect("a skin").remove("cutout");
    let errors = open(doc).expect_err("nothing to cut from");
    assert!(errors.iter().any(|p| p.path == "looks.tile.cutout"), "{errors:?}");
}

#[test]
fn walls_of_cards_keep_the_inks_they_were_given() {
    let skins = builtin_skins().expect("packed skins");
    for name in [
        "samizdat",
        "radiograph",
        "afterimage",
        "witching",
        "orrery",
        "remnant",
        "flaming-dome",
        "sanguine",
        "goldtassel",
    ] {
        let id = format!("aurestia.{name}");
        let skin = skins.iter().find(|skin| skin.id == id).expect(name);
        let resolved = ResolvedSkin::new(skin, &theme());
        for (variant, look) in &skin.looks {
            let drawn = &resolved.looks[variant];
            assert!(drawn.warnings.is_empty(), "{name} {variant:?} {:?}", drawn.warnings);
            // Another colour here means that the chosen one could not be read on this card.
            assert_eq!(Ok(drawn.ink), look.ink.parse::<Rgba>(), "{name} {variant:?}");
            assert_eq!(
                Ok(drawn.ink_muted),
                look.ink_muted.parse::<Rgba>(),
                "{name} {variant:?}"
            );
        }
        for widget in [
            "queues",
            "library",
            "radio",
            "sources",
            "downloads",
            "bookmarks",
            "favourites",
        ] {
            let layers = resolved.emblem(widget, None);
            assert!((4..=16).contains(&layers.len()), "{name} {widget}: {}", layers.len());
            assert!(
                layers.iter().any(|item| item.layer.motion != LayerMotion::Still),
                "{name} {widget} moves"
            );
        }
    }
}

#[test]
fn missing_variant_looks_like_tile() {
    let mut doc = plain();
    doc["looks"]["future"] = json!({});
    doc["ornaments"] = json!({"tile":[{"at":{"x":"left","y":"top"},"size":[1,1],"layers":[{"path":"M1 2L3 4"}]}]});
    let read = open(doc).expect("unknown variant left out");
    assert!(read.copy_on_edit && read.notes.iter().any(|p| p.path == "looks.future"));
    let resolved = ResolvedSkin::new(&read.skin, &theme());
    let style = TileStyle {
        variant: Variant::Hero,
        ..TileStyle::default()
    };
    assert_eq!(resolved.tile(&style), resolved.tile(&TileStyle::default()));
}

#[test]
fn own_tile_colours_only_warn() {
    let resolved = ResolvedSkin::new(&Skin::default(), &theme());
    let style = TileStyle {
        ink: Some("#333333".into()),
        fill: Some(Paint::Solid("#333333".into())),
        ..TileStyle::default()
    };
    let drawn = resolved.tile(&style);
    assert_eq!(drawn.ink, Rgba(0x333333ff));
    assert_eq!(drawn.fill, DrawnPaint::Solid(drawn.ink));
    assert!(drawn.warnings.iter().any(|p| p.path == "style.ink"));
}

#[test]
fn problems_are_listed_all_at_once() {
    let mut doc = plain();
    doc["looks"]["tile"]["ink"] = json!("bogus");
    doc["looks"]["tile"]["border"] = json!({"width":1,"color":"#XXXXXX"});
    doc["gauge"] = json!({"fill":"missing","track":"no"});
    doc["fonts"] = json!({"body":{"file":"../bad.ttf"}});
    doc["motion"] = json!({"press":"unknown"});
    let errors = open(doc).expect_err("invalid colours and paths");
    for path in [
        "looks.tile.ink",
        "looks.tile.border.color",
        "gauge.fill",
        "gauge.track",
        "fonts.body.file",
        "motion.press",
    ] {
        assert!(errors.iter().any(|p| p.path == path), "{path}: {errors:?}");
    }
}

#[test]
fn unreadable_skin_is_refused() {
    for fill in [
        json!("#777777"),
        json!("#FFFFFF"),
        json!({"angle":90,"stops":[{"at":0,"color":"#111111"},{"at":1,"color":"#EEEEEE"}]}),
    ] {
        let mut doc = plain();
        doc["looks"]["tile"]["ink"] = json!("#FFFFFF");
        doc["looks"]["tile"]["fill"] = fill;
        assert!(
            open(doc)
                .expect_err("low contrast")
                .iter()
                .any(|p| p.path == "looks.tile.ink")
        );
    }
    let mut doc = plain();
    doc["looks"]["tile"]["ink"] = json!("#FFFFFF10");
    assert!(open(doc.clone()).is_err());
    doc["looks"] = json!({});
    assert!(
        open(doc)
            .expect_err("missing tile")
            .iter()
            .any(|p| p.path == "looks.tile")
    );
}

#[test]
fn accent_follows_cover_and_stays_readable() {
    let mut doc = plain();
    doc["looks"]["tile"]["ink"] = json!("accent");
    let skin = open(doc).expect("readable at default accent").skin;
    let mut seed = 0xabba_711eu32;
    let mut colors = theme();
    let bg = Rgb::from_u32(0x101010);
    for _ in 0..500 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        colors.accent = Rgba(seed | 255);
        let resolved = ResolvedSkin::new(&skin, &colors);
        let drawn = resolved.tile(&TileStyle::default());
        assert!(contrast_ratio(Rgb::from_u32(drawn.ink.0 >> 8), bg) >= 4.5);
        if contrast_ratio(Rgb::from_u32(colors.accent.0 >> 8), bg) >= 1.5 {
            assert_eq!(drawn.accent, colors.accent);
        }
        if contrast_ratio(Rgb::from_u32(colors.accent.0 >> 8), bg) >= 4.5 {
            assert_eq!(drawn.ink, colors.accent);
        }
    }
}

#[test]
fn signs_and_accents_stay_visible_on_every_tile() {
    let sign: Emblem = serde_json::from_value(json!({"layers": [
        {"path": "M0 0H9V9Z", "color": "ink"},
        {"path": "M0 0H9V9Z", "color": "accent"},
        {"path": "M0 0H9V9Z", "color": "accentInk"},
        {"path": "M0 0H9V9Z", "color": "#123456"},
    ]}))
    .expect("sign");
    let draw = |fill: &str, ink: &str, accent: u32| {
        let mut doc = plain();
        doc["looks"]["tile"]["fill"] = json!(fill);
        doc["looks"]["tile"]["ink"] = json!(ink);
        let mut colors = theme();
        colors.accent = Rgba(accent);
        let skin = ResolvedSkin::new(&open(doc).expect("skin").skin, &colors);
        let tile = skin.tile(&TileStyle::default());
        let sign: Vec<_> = skin.sign("any", Some(&sign), &tile).iter().map(|l| l.color).collect();
        (tile, sign)
    };
    // Red on red: the ink takes its place, and the red shows through what lies on it.
    let (tile, sign_on) = draw("#B01F38", "#FFFFFF", 0xD128_43FF);
    assert_eq!((tile.accent, tile.accent_ink), (tile.ink, Rgba(0xB01F_38FF)));
    assert_eq!(sign_on, [tile.ink, tile.ink, tile.accent_ink, Rgba(0x1234_56FF)]);
    // Red on blue is as bright, but plain to see.
    assert_eq!(draw("#4256CD", "#FFFFFF", 0xD128_43FF).0.accent, Rgba(0xD128_43FF));
    // Words on the scene keep the colour that the skin chose for it.
    let mut doc = plain();
    doc["base"] = json!("light");
    doc["looks"]["bare"] = json!({"fill": "#00000000", "ink": "#1F2A63", "inkMuted": "#2C356B", "corner": "square"});
    let bare = ResolvedSkin::new(&open(doc).expect("skin").skin, &theme()).tile(&TileStyle {
        variant: Variant::Bare,
        ..TileStyle::default()
    });
    assert_eq!((bare.ink, bare.ink_muted), (Rgba(0x1F2A_63FF), Rgba(0x2C35_6BFF)));
}

#[test]
fn missing_font_uses_ui_face() {
    let mut doc = plain();
    doc["fonts"] = json!({"display":{"file":"type/missing.ttf","family":"Missing","weight":700}});
    let dir = tempfile::tempdir().expect("folder");
    fs::write(dir.path().join("skin.json"), doc.to_string()).expect("skin");
    let read = Skin::load_with_notes(dir.path()).expect("fallback");
    assert_eq!(
        read.skin.fonts.display,
        FontRef {
            weight: 700,
            ..FontRef::default()
        }
    );
    assert!(read.notes.iter().any(|p| p.path == "fonts.display.file"));
    assert!(read.skin.save(dir.path()).is_err(), "preserve partially read original");
}

#[test]
fn emblem_and_ornament_limits() {
    let mut doc = plain();
    let valid = json!({"path":"M1 1L2 2","dash":[1,2,3,4,5,6,7,8],"beats":0.25});
    let edge = format!("M1 1L2 2{}", " ".repeat(4088));
    let mut layers = vec![
        json!({"path":edge,"beats":64}),
        json!({"path":format!("{edge} ")}),
        json!({"path":"<path/>"}),
        json!({"path":"M0 1L4"}),
        json!({"path":"M0 1","dash":[0]}),
        json!({"path":"M0 1","dash":[1,2,3,4,5,6,7,8,9]}),
        json!({"path":"M0 1","beats":0.249}),
        json!({"path":"M0 1","beats":64.01}),
        json!({"path":"M0 1","beats":"fast"}),
        json!({"path":"M0 1A1 2 3 2 0 4 5"}),
    ];
    layers.extend(vec![valid.clone(); 16]);
    doc["emblems"] = json!({"test":{"layers":layers}});
    let ornament = json!({"layers":vec![valid.clone(); 3],"at":{"x":"stretch","y":"bottom"},"size":[2,1]});
    doc["ornaments"] = json!({"tile":vec![ornament.clone();9],"hero":[ornament]});
    doc["ornaments"]["hero"][0]["layers"] = json!(vec![valid; 25]);
    let read = open(doc).expect("recover");
    assert_eq!(read.skin.emblems["test"].layers.len(), 16);
    assert_eq!(read.skin.emblems["test"].layers[0].path.len(), 4096);
    assert_eq!(read.skin.ornaments[&Variant::Tile].len(), 8);
    assert_eq!(read.skin.ornaments[&Variant::Hero][0].layers.len(), 24);
    for (i, field) in [
        (1, "path"),
        (2, "path"),
        (3, "path"),
        (4, "dash"),
        (5, "dash"),
        (6, "beats"),
        (7, "beats"),
        (8, "beats"),
        (9, "path"),
    ] {
        let path = format!("emblems.test.layers[{i}].{field}");
        assert!(read.notes.iter().any(|p| p.path == path), "{path}: {:?}", read.notes);
    }
    for path in [
        "emblems.test.layers[25]",
        "ornaments.tile[8]",
        "ornaments.hero[0].layers[24]",
    ] {
        assert!(read.notes.iter().any(|p| p.path == path), "{path}: {:?}", read.notes);
    }
}

#[test]
fn skin_emblem_beats_the_widgets_own() {
    let mut doc = plain();
    doc["emblems"] = json!({"radio":{"layers":[{"path":"M0 0H1","color":"accent"}]}});
    let own: Emblem = serde_json::from_value(json!({"layers":[{"path":"M1 1V3","color":"accent"}]})).expect("emblem");
    let colors = theme();
    let resolved = ResolvedSkin::new(&open(doc).expect("read").skin, &colors);
    let chosen = resolved.emblem("radio", Some(&own));
    let fallback = resolved.emblem("other", Some(&own));
    assert_eq!(chosen[0].layer.path, "M0 0H1");
    assert_eq!(fallback[0].layer.path, "M1 1V3");
    assert_eq!(chosen[0].color, colors.accent);
    assert_eq!(fallback[0].color, colors.accent);
    assert!(resolved.emblem("other", None).is_empty());
}

#[test]
fn nothing_outside_the_folder() {
    for file in [
        "../file",
        "a/../file",
        r"a\..\file",
        "/file",
        r"C:\file",
        r"\\host\share",
        "C:file",
    ] {
        let mut doc = plain();
        doc["fonts"] = json!({"body":{"file":file}});
        doc["icon"] = json!({"folder":file});
        doc["looks"]["tile"]["texture"] = json!({"file":file});
        doc["sfx"] = json!({"open":file});
        let errors = open(doc).expect_err("unsafe paths");
        for path in ["fonts.body.file", "icon.folder", "looks.tile.texture.file", "sfx.open"] {
            assert!(errors.iter().any(|p| p.path == path), "{path}: {errors:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_escape_the_skin() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().expect("folder");
    let elsewhere = tempfile::tempdir().expect("other folder");
    let file = root.path().join("skin.json");
    symlink(elsewhere.path().join("target"), &file).expect("dangling link");
    assert!(Skin::default().save(root.path()).is_err());
    assert!(!elsewhere.path().join("target").exists());
    fs::remove_file(&file).expect("remove link");
    symlink(elsewhere.path(), root.path().join("icons")).expect("directory link");
    let mut doc = plain();
    doc["icon"] = json!({"folder":"icons"});
    fs::write(file, doc.to_string()).expect("skin");
    assert!(Skin::load(root.path()).is_err());
}

#[test]
fn only_drawable_ornaments_spend_the_shared_budget() {
    let mut doc = plain();
    let layer = json!({"path":"M1 1H2"});
    let item = json!({"layers":vec![layer;13],"at":{"x":"right","y":"bottom"},"size":[1,1]});
    doc["ornaments"] = json!({"tile":[item,item,item,item]});
    doc["ornaments"]["tile"][0]["layers"] = json!([]);
    doc["ornaments"]["tile"][1]["size"] = json!([0, 1]);
    let read = open(doc).expect("recover ornaments");
    let kept = &read.skin.ornaments[&Variant::Tile];
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].layers.len(), 13);
    assert_eq!(kept[1].layers.len(), 11);
    for path in [
        "ornaments.tile[0].layers",
        "ornaments.tile[1].size",
        "ornaments.tile[3].layers[11]",
    ] {
        assert!(read.notes.iter().any(|p| p.path == path), "{path}: {:?}", read.notes);
    }
}

#[test]
fn words_on_a_strong_colour_can_be_read() {
    use au_contracts::theme::Rgba;
    use au_theme::tokens::words_on;
    assert_eq!(words_on(Rgba(0x0000_FFFF)), Rgba(0xFFFF_FFFF), "white on pure blue");
    assert_eq!(words_on(Rgba(0x2ADC_D0FF)), Rgba(0x1111_14FF), "dark on turquoise");
}
