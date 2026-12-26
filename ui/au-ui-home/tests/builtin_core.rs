//! A strip of the four real widget frames on the lobby's tile material.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

// Share the stage painters without making them public for the screenshot harness.
#[path = "../src/card.rs"]
mod card;
// Only its ornaments are drawn here.
#[allow(dead_code)]
#[path = "../src/decor.rs"]
#[expect(dead_code, reason = "the tiles use more of it than this picture does")]
mod decor;
#[path = "../src/material.rs"]
mod material;

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use au_contracts::engine::{CoverData, EngineApi as _, PlayStatus, PlaybackSlice, Query, QueryResult, WidgetsSlice};
use au_contracts::home::{TileStyle, Variant};
use au_contracts::ids::CoverId;
use au_contracts::theme::{Rgba, ThemeMode};
use au_contracts::widget::WidgetFrame;
use au_testkit::FakeEngine;
use au_theme::skin::ResolvedSkin;
use au_ui_home::blocks::{self, BlockCx, BlockTree};
use au_ui_kit::testing::{shot, theme};
use au_ui_kit::{Nav, UiCx, colour, home};
use decor::Tempo;
use gpui_kit::{
    AppContext as _, Bounds, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, linear_color_stop, linear_gradient, point, px, size,
};
use serde_json::{Value, json};

const UNIT: f32 = 12.;
const GAP: f32 = 24.;

fn covers(engine: &FakeEngine) {
    let inks = [
        (0xcc3467, 0xffd98c),
        (0x285982, 0x92eed1),
        (0xd65d34, 0xffeba3),
        (0x5442ac, 0xffb694),
        (0x168080, 0xffdc94),
        (0xdf8097, 0x4f2049),
        (0x28215b, 0x96bfff),
        (0xbfc748, 0x423155),
        (0x317194, 0xffdf54),
        (0x993764, 0xf5a6de),
        (0x449670, 0x263369),
        (0xb74529, 0xffba82),
        (0x735496, 0xe2d9ff),
        (0xdfa736, 0x302040),
    ];
    for (index, (paper, ink)) in inks.into_iter().enumerate() {
        let id = CoverId(index as i64 + 1);
        let image = image::RgbaImage::from_fn(128, 128, |x, y| {
            let a = x.abs_diff(64);
            let b = y.abs_diff(64);
            let mark = match index % 5 {
                0 => (a * a + b * b < 42 * 42) ^ ((x + y) % 38 < 6),
                1 => ((x + 2 * y) % 52 < 19) ^ (a + b < 44),
                2 => (a + b) % 28 < 12,
                3 => (a < 31 && b < 31) ^ (x > y),
                _ => (x / 32 + y / 32) % 2 == 1,
            };
            let rgb: u32 = if mark { ink } else { paper };
            image::Rgba([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255])
        });
        let mut png = Cursor::new(Vec::new());
        image
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("generated cover");
        for px in [64, 128, 256, 512] {
            engine.answer(
                Query::Cover { id, px },
                QueryResult::Cover(CoverData::Bytes(png.get_ref().clone())),
            );
        }
    }
}

fn engine(id: &str, raw: &Value) -> Arc<FakeEngine> {
    let engine = FakeEngine::new();
    engine.set_theme(theme(ThemeMode::Dark));
    let mut lobby = engine.slices().home.borrow().as_ref().clone();
    lobby.skin = Arc::new(
        au_theme::skin::builtin_skins()
            .expect("skins")
            .into_iter()
            .find(|skin| skin.id == "aurestia.signal")
            .expect("Signal skin"),
    );
    // BlockCx::new uses the Tile look. Keep its text and controls in the same
    // variant as the surface without changing the skin outside this preview.
    let skin = Arc::make_mut(&mut lobby.skin);
    if let Some(look) = skin.looks.get(&Variant::Tile).cloned() {
        skin.looks.insert(Variant::Tile, look);
    }
    engine.set_home(lobby);
    let installed = serde_json::from_value(json!({
        "id":id, "name":raw["name"], "version":raw["version"], "author":raw["author"],
        "kind":"blocks", "origin":"builtin", "grants":raw["uses"], "emblem":raw["emblem"],
        "min":raw["size"]["min"], "default":raw["size"]["default"], "max":raw["size"]["max"],
        "settings":[], "state":{"kind":"ready"}
    }))
    .expect("built-in widget");
    engine.set_widgets(WidgetsSlice {
        installed: vec![installed],
        ..WidgetsSlice::default()
    });
    engine.set_playback(PlaybackSlice {
        status: PlayStatus::Playing,
        position_ms: 82_000,
        duration_ms: 226_000,
        ..PlaybackSlice::default()
    });
    covers(&engine);
    engine
}

struct Sample {
    instance: String,
    frame: WidgetFrame,
    tree: BlockTree,
    width: f32,
    height: f32,
}

impl Sample {
    fn read(id: &str, state: &str, [w, h]: [f32; 2]) -> Self {
        let instance = format!("{state}-{w}x{h}");
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/au-widgets/tests/golden")
            .join(id)
            .join(format!("{instance}.json"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let frame: WidgetFrame = serde_json::from_slice(&bytes).expect("golden frame");
        assert_ne!(frame.revision, 0);
        Self {
            instance,
            frame,
            tree: BlockTree::default(),
            width: w * UNIT,
            height: h * UNIT,
        }
    }
}

struct Preview {
    ui: UiCx,
    id: &'static str,
    samples: [Sample; 4],
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slices = self.ui.engine.slices();
        let lobby = slices.home.borrow();
        let skin = ResolvedSkin::new(&lobby.skin, &slices.theme.borrow().tokens);
        let folder = lobby.skin.id.strip_prefix("aurestia.");
        let look = skin.tile(&TileStyle {
            variant: Variant::Tile,
            ..TileStyle::default()
        });
        let family = material::family(&look.font, folder, cx);
        let tempo = Tempo::new(true, true, true, 0., 120.);
        assert!(tempo.fps().is_none());
        let mut strip = div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(GAP))
            .p(px(GAP))
            .bg(linear_gradient(
                135.,
                linear_color_stop(colour(Rgba(0x1f2444ff)), 0.),
                linear_color_stop(colour(Rgba(0x69465aff)), 1.),
            ));
        for sample in &mut self.samples {
            let bounds = Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(sample.width), px(sample.height)),
            };
            let mut tile = div()
                .id(sample.instance.clone())
                .relative()
                .flex_shrink_0()
                .opacity(look.opacity)
                .w(bounds.size.width)
                .h(bounds.size.height)
                .child(material::surface(&look, bounds, UNIT, folder, window, cx));
            for ornament in &look.ornaments {
                tile = tile.child(decor::ornament(
                    ornament,
                    bounds,
                    UNIT,
                    tempo,
                    colour(look.accent),
                    window,
                    cx,
                ));
            }
            if let Some(bar) = material::bar(&skin, &look, UNIT, tempo) {
                tile = tile.child(bar);
            }
            let pad = look.pad * UNIT;
            let area = size(px(sample.width - 2. * pad), px(sample.height - 2. * pad));
            let mut context = BlockCx::new(&self.ui, &mut sample.tree, &sample.instance, self.id, UNIT, cx);
            let body = div()
                .absolute()
                .left(px(pad))
                .top(px(pad))
                .w(area.width)
                .h(area.height)
                .overflow_hidden()
                .font_family(family.clone())
                .font_weight(FontWeight(f32::from(look.font.weight)))
                .text_size(px(14. * look.text_scale))
                .text_color(colour(look.ink))
                .child(blocks::draw(&sample.frame, area, &mut context));
            strip = strip.child(tile.child(body));
        }
        strip
    }
}

fn picture(id: &'static str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = root.join("../../assets/widgets").join(id).join("widget.json");
    let raw: Value = serde_json::from_slice(&std::fs::read(manifest).expect("widget")).expect("manifest");
    let dimensions = |name: &str| serde_json::from_value::<[f32; 2]>(raw["size"][name].clone()).expect("size");
    // Show the selected playlist's mosaic and rows alongside the automatic folder.
    let large = if id == "playlists" { "selected" } else { "normal" };
    let samples = [
        Sample::read(id, large, dimensions("max")),
        Sample::read(id, "normal", dimensions("default")),
        Sample::read(id, "normal", dimensions("min")),
        Sample::read(id, "normal", [14., 7.5]),
    ];
    let width = samples.iter().map(|s| s.width).sum::<f32>() + GAP * 5.;
    let height = samples[0].height + GAP * 2.;
    let engine = engine(id, &raw);
    std::fs::create_dir_all(root.join("tests/shots/builtin_core")).expect("picture folder");
    shot(
        &format!("builtin_core/{id}"),
        size(px(width), px(height)),
        ThemeMode::Dark,
        |_, cx| {
            let ui = UiCx {
                engine,
                nav: Nav::new(home(), cx),
            };
            ui.share(cx);
            cx.new(|_| Preview { ui, id, samples }).into()
        },
    );
}

#[test]
fn core_tiles_at_four_sizes() {
    for id in [
        "now-playing",
        "queues",
        "library",
        "mixes",
        "radio",
        "playlists",
        "sources",
        "downloads",
        "top",
        "recent",
        "artists",
        "favourites",
        "sleep",
        "ambient",
    ] {
        picture(id);
    }
}
