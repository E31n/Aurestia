//! A full HD stage with twenty independent widgets. Start with --paused for the idle budget.

use std::sync::Arc;

use au_contracts::audio::{PcmTap, TapInfo};
use au_contracts::engine::{HomeSlice, PlayStatus, PlaybackSlice};
use au_contracts::home::{HomeDoc, Rect};
use au_contracts::theme::ThemeMode;
use au_contracts::widget::{Block, Color, Node, TextAlign, TextRole, TextValue, WidgetFrame};
use au_testkit::FakeEngine;
use au_ui_kit::{Nav, Registry, UiCx, home};
use gpui_kit::component::Root;
use gpui_kit::{App, AppContext as _, TaskExt as _, WindowBounds, WindowOptions, px, size};

/// A bass signal for the visualizer tap. No audio output is opened.
struct Bass;

impl PcmTap for Bass {
    fn latest(&self, out: &mut [f32]) -> TapInfo {
        for (index, sample) in out.iter_mut().enumerate() {
            *sample = (std::f32::consts::TAU * 80. * index as f32 / 48_000.).sin();
        }
        TapInfo {
            sample_rate_hz: 48_000,
            written: out.len() as u32,
            playing: true,
        }
    }
}

fn sample() -> Result<Arc<FakeEngine>, String> {
    let engine = FakeEngine::new();
    let mut doc: HomeDoc = serde_json::from_str(include_str!("../../../plan/contracts/golden/signal-lobby.json"))
        .map_err(|error| error.to_string())?;
    let skin = au_theme::skin::builtin_skins()
        .map_err(|errors| format!("{errors:?}"))?
        .into_iter()
        .find(|skin| skin.id == doc.skin.id)
        .ok_or("missing reference skin")?;
    let source = doc.layouts.landscape.tiles;
    doc.layouts.landscape.tiles = source
        .iter()
        .cycle()
        .take(20)
        .enumerate()
        .map(|(i, tile)| {
            let mut tile = tile.clone();
            tile.id = format!("sample-{i}");
            tile.rect = Rect {
                x: 1. + (i % 5) as f32 * 32.,
                y: 1. + (i / 5) as f32 * 22.,
                w: 30.,
                h: 20.,
            };
            let block = Block::Text {
                value: TextValue::Fixed(tile.widget.clone()),
                role: TextRole::Body,
                color: Color::Token("ink".into()),
                align: TextAlign::Start,
                lines: 1,
                scale: 1.,
            };
            engine.set_frame(
                &tile.id,
                WidgetFrame {
                    root: Node {
                        block,
                        ..Node::default()
                    },
                    revision: 1,
                },
            );
            tile
        })
        .collect();
    engine.set_home(HomeSlice {
        doc: Arc::new(doc),
        skin: Arc::new(skin),
        ..HomeSlice::default()
    });
    let mut theme = au_ui_kit::testing::theme(ThemeMode::Dark);
    theme.reduce_motion = false;
    engine.set_theme(theme);
    let paused = std::env::args().any(|arg| arg == "--paused");
    engine.set_playback(PlaybackSlice {
        status: if paused {
            PlayStatus::Paused
        } else {
            PlayStatus::Playing
        },
        ..PlaybackSlice::default()
    });
    if !paused {
        engine.set_tap(Some(Arc::new(Bass)));
    }
    Ok(engine)
}

fn main() -> Result<(), String> {
    let engine = sample()?;
    gpui_kit::application()
        .with_assets(au_ui_kit::Assets)
        .run(move |cx: &mut App| {
            au_ui_kit::init(cx);
            let ui = UiCx {
                engine,
                nav: Nav::new(home(), cx),
            };
            ui.share(cx);
            au_ui_kit::set_theme(&ui.engine.slices().theme.borrow(), cx);
            let mut reg = Registry::default();
            au_ui_home::register(&mut reg);
            reg.install(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1920.), px(1080.)), cx)),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                let view = Registry::open(home(), &ui, window, cx);
                cx.new(|cx| Root::new(view, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}
