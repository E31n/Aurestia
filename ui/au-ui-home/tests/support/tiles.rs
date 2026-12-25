//! Draw the checked widget frames in a row, using the same skin and scale for all four sizes.
#![cfg(test)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use au_contracts::engine::{CoverData, EngineApi as _, PlayStatus, PlaybackSlice, Query, QueryResult, WidgetsSlice};
use au_contracts::home::{ArtState, Corner, SkinBase, TileStyle, Variant};
use au_contracts::ids::CoverId;
use au_contracts::theme::{Rgba, ThemeMode};
use au_contracts::widget::{Block, Node, WidgetFrame};
use au_testkit::{FakeEngine, FakeTap};
use au_theme::skin::{DrawnPaint, DrawnTile, ResolvedSkin};
use au_ui_home::blocks::{self, BlockCx, BlockTree};
use au_ui_kit::testing::{shot, theme};
use au_ui_kit::{Nav, UiCx, colour, home};
use gpui_kit::{
    App, AppContext as _, Context, Div, IntoElement, ParentElement as _, Render, Styled as _, Window, div,
    linear_color_stop, linear_gradient, px, size,
};
use serde_json::{Value, json};

pub const UNIT: f32 = 12.;
pub const PHONE: [f32; 2] = [14., 7.5];
const GAP: f32 = 24.;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("project")
}

pub fn manifest(id: &str) -> Value {
    let path = root().join("assets/widgets").join(id).join("widget.json");
    serde_json::from_slice(&std::fs::read(path).expect("built-in widget")).expect("manifest")
}

fn read(id: &str, name: &str) -> WidgetFrame {
    let path = root().join("crates/au-widgets/tests/golden").join(id).join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).expect("checked frame")
}

pub fn frame(id: &str, [w, h]: [f32; 2]) -> WidgetFrame {
    read(id, &format!("normal-{w}x{h}.json"))
}

// Original, small geometric covers with different colours and a moving horizon.
fn art(index: u32) -> image::RgbaImage {
    let colors = [
        [219, 87, 69],
        [44, 158, 159],
        [153, 90, 171],
        [87, 109, 203],
        [211, 145, 55],
        [94, 151, 91],
        [218, 90, 145],
    ];
    let [r, g, b]: [u8; 3] = colors[index as usize % colors.len()];
    image::RgbaImage::from_fn(96, 96, |x, y| {
        let sun = 25 + index * 13 % 46;
        let ridge = 39 + (x + index * 9).abs_diff(64) % 32;
        let rgb = if y > 80 - x / 4 {
            [32, 28, 61]
        } else if y > ridge {
            [r / 2, g / 2, b / 2]
        } else if x.abs_diff(sun).pow(2) + y.abs_diff(34).pow(2) < 289 {
            [255, 225, 168]
        } else {
            [r, g, b]
        };
        image::Rgba([rgb[0], rgb[1], rgb[2], 255])
    })
}

fn covers(engine: &FakeEngine) {
    for i in 1..=14 {
        let id = CoverId(i64::from(i));
        let mut png = std::io::Cursor::new(Vec::new());
        art(i)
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

pub fn engine(id: &str, variant: Variant, animated: bool) -> Arc<FakeEngine> {
    let engine = FakeEngine::new();
    let mut theme = theme(ThemeMode::Dark);
    theme.reduce_motion = !animated;
    engine.set_theme(theme);
    let mut skin = au_theme::skin::builtin_skins()
        .expect("skins")
        .into_iter()
        .filter(|skin| skin.base == SkinBase::Dark)
        .max_by_key(|skin| (skin.id == "aurestia.afterglow", skin.looks.contains_key(&variant)))
        .expect("dark built-in skin");
    // BlockCx::new takes the default look. Give the preview the requested variant's inks.
    if let Some(look) = skin.looks.get(&variant).cloned() {
        skin.looks.insert(Variant::Tile, look);
    }
    let mut lobby = engine.slices().home.borrow().as_ref().clone();
    lobby.skin = Arc::new(skin);
    engine.set_home(lobby);
    let raw = manifest(id);
    let sizes = &raw["size"];
    engine.set_widgets(WidgetsSlice {
        installed: vec![
            serde_json::from_value(json!({
                "id":id, "name":raw["name"], "version":raw["version"], "author":raw["author"],
                "kind":"blocks", "origin":"builtin", "grants":raw["uses"], "emblem":raw["emblem"],
                "min":sizes["min"], "default":sizes["default"], "max":sizes["max"],
                "settings":[], "state":{"kind":"ready"}
            }))
            .expect("installed widget"),
        ],
        ..WidgetsSlice::default()
    });
    let mut play = PlaybackSlice {
        status: PlayStatus::Playing,
        position_ms: 82_000,
        duration_ms: 226_000,
        ..PlaybackSlice::default()
    };
    play.dsp.volume = 0.68;
    engine.set_playback(play);
    if id == "visualizer" {
        let signal = (0..8192)
            .map(|i| {
                let x = i as f32;
                0.38 * (x * 0.021).sin() + 0.23 * (x * 0.129).sin() + 0.12 * (x * x * 0.00007).sin()
            })
            .collect();
        engine.set_tap(Some(FakeTap::playing(signal, 48_000)));
    }
    covers(&engine);
    engine
}

pub fn share(engine: Arc<FakeEngine>, cx: &mut App) -> UiCx {
    let ui = UiCx {
        engine,
        nav: Nav::new(home(), cx),
    };
    ui.share(cx);
    ui
}

struct Sample {
    dimensions: [f32; 2],
    frame: WidgetFrame,
    tree: BlockTree,
}

struct Strip {
    ui: UiCx,
    id: &'static str,
    look: DrawnTile,
    samples: Vec<Sample>,
}

fn surface(look: &DrawnTile) -> Div {
    let radius = if look.corner == Corner::Round {
        look.corner_size * UNIT
    } else {
        0.
    };
    let mut face = div().absolute().inset_0().rounded(px(radius));
    face = match &look.fill {
        DrawnPaint::Solid(color) => face.bg(colour(*color)),
        DrawnPaint::Linear { angle, stops } => {
            let first = stops.first().expect("gradient start");
            let last = stops.last().expect("gradient end");
            face.bg(linear_gradient(
                *angle,
                linear_color_stop(colour(first.color), first.at),
                linear_color_stop(colour(last.color), last.at),
            ))
        }
    };
    if let Some(border) = &look.border {
        face = face.border(px(border.width * UNIT)).border_color(colour(border.color));
    }
    face
}

impl Render for Strip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut strip = div()
            .size_full()
            .flex()
            .items_center()
            .p(px(GAP))
            .gap(px(GAP))
            .bg(linear_gradient(
                145.,
                linear_color_stop(colour(Rgba(0x23243fff)), 0.),
                linear_color_stop(colour(Rgba(0x754559ff)), 1.),
            ));
        for (index, sample) in self.samples.iter_mut().enumerate() {
            let [w, h] = sample.dimensions.map(|units| px(units * UNIT));
            let instance = format!("{}-{index}", self.id);
            let mut ctx = BlockCx::new(&self.ui, &mut sample.tree, &instance, self.id, UNIT, cx);
            let blocks = blocks::draw(&sample.frame, size(w, h), &mut ctx);
            strip = strip.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .w(w)
                    .h(h)
                    .child(surface(&self.look))
                    .child(blocks),
            );
        }
        strip
    }
}

struct Picture(PathBuf);

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Picture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("aurestia-lobby-{}.png", std::process::id()));
        art(7).save(&path).expect("sample picture");
        Self(path)
    }

    fn supply(&self, node: &mut Node) {
        match &mut node.block {
            Block::Picture { art, .. } => {
                *art = ArtState::Ready {
                    path: self.0.to_string_lossy().into_owned(),
                    width: 96,
                    height: 96,
                    moving: false,
                    page: None,
                };
            }
            Block::Stack { children } => {
                for child in children {
                    self.supply(child);
                }
            }
            _ => {}
        }
    }
}

pub fn picture(suite: &str, id: &'static str, variant: Variant) {
    std::fs::create_dir_all(format!("tests/shots/{suite}")).expect("picture folder");
    let raw = manifest(id);
    let dimensions = |key: &str| serde_json::from_value::<[f32; 2]>(raw["size"][key].clone()).expect("size");
    let sizes = [dimensions("max"), dimensions("default"), dimensions("min"), PHONE];
    let width = sizes.iter().map(|s| s[0] * UNIT).sum::<f32>() + GAP * 5.;
    let height = sizes.iter().map(|s| s[1] * UNIT).fold(0., f32::max) + GAP * 2.;
    let engine = engine(id, variant, id == "visualizer");
    let skin = ResolvedSkin::new(
        &engine.slices().home.borrow().skin,
        &engine.slices().theme.borrow().tokens,
    );
    let look = skin.tile(&TileStyle {
        variant,
        ..TileStyle::default()
    });
    let photo = (id == "picture").then(Picture::new);
    let samples = sizes
        .into_iter()
        .map(|dimensions| {
            let frame = if let Some(photo) = &photo {
                let mut sample = read(id, "caption.json");
                photo.supply(&mut sample.root);
                sample
            } else {
                frame(id, dimensions)
            };
            Sample {
                dimensions,
                frame,
                tree: BlockTree::default(),
            }
        })
        .collect();
    shot(
        &format!("{suite}/{id}"),
        size(px(width), px(height)),
        ThemeMode::Dark,
        |_, cx| {
            let ui = share(engine, cx);
            cx.new(|_| Strip { ui, id, look, samples }).into()
        },
    );
}
