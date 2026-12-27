//! Pictures of a view, drawn without a window and compared with the one somebody has looked at. For tests only.

use std::borrow::Cow;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use au_contracts::engine::ThemeSlice;
use au_contracts::home::Accent;
use au_contracts::theme::{Rgba, ThemeMode, ThemeTokens};
use gpui_kit::component::Root;
use gpui_kit::{AnyView, App, AppContext, HeadlessAppContext, Pixels, Result, Size, Window, px};
use gpui_renderer_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};
use image::RgbaImage;

/// The window of most pictures.
pub const DESKTOP: Size<Pixels> = Size {
    width: px(1280.0),
    height: px(800.0),
};

/// Graphics cards round differently. Only a channel that is off by more than this counts.
const SAME: u8 = 8;
/// The share of pixels that may be different.
const TOLERANCE: f64 = 0.005;

/// Draws a view in a window of this size. Nothing moves in it, so the same view gives the same picture.
///
/// `build` gets an app in which [`init`](crate::init) has run. When the view needs more, like a shared
/// [`UiCx`](crate::UiCx), it does that first.
pub fn draw(
    size: Size<Pixels>,
    mode: ThemeMode,
    build: impl FnOnce(&mut Window, &mut App) -> AnyView,
) -> Result<RgbaImage> {
    draw_after(size, mode, build, None::<fn(&mut Window, &mut App)>)
}

fn draw_after(
    size: Size<Pixels>,
    mode: ThemeMode,
    build: impl FnOnce(&mut Window, &mut App) -> AnyView,
    interact: Option<impl FnOnce(&mut Window, &mut App)>,
) -> Result<RgbaImage> {
    // Each one has a renderer of its own, and that takes memory.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);

    let text = Arc::new(CosmicTextSystem::new_without_system_fonts(crate::FONT));
    let renderer = || Ok(Some(Box::new(WgpuHeadlessRenderer::new()?) as Box<_>));
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(crate::Assets), renderer);
    cx.update(|cx| {
        // GPUI panics when it finds neither a family nor one of its own replacements. This is one of those, and it has the
        // letters that Inter lacks. No font of the computer is used, so every computer draws the same picture.
        let fallback = Cow::Borrowed(include_bytes!("../tests/fonts/NotoSans-Regular.ttf").as_slice());
        cx.text_system().add_fonts(vec![fallback])?;
        crate::init(cx);
        crate::set_theme(&theme(mode), cx);
        Ok::<_, gpui_kit::private::anyhow::Error>(())
    })?;
    let window = cx.open_window(size, |window, cx| {
        let view = build(window, cx);
        cx.new(|cx| Root::new(view, window, cx))
    })?;
    // Else a pixel of the window would be four in the picture.
    cx.simulate_window_scale_factor_change(window.into(), 1.0);
    cx.run_until_parked();
    if let Some(interact) = interact {
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            interact(window, cx);
        })?;
        cx.run_until_parked();
    }
    cx.capture_screenshot(window.into())
}

/// [`draw`]s a view and compares it with `tests/shots/<name>.png` of the crate that is being tested.
///
/// Run the test with `UPDATE_SHOTS=1` to keep what it draws, and look at the picture before you commit it.
///
/// # Panics
///
/// When they differ. What was drawn lies next to the old picture then, with a map of the difference.
#[track_caller]
pub fn shot(name: &str, size: Size<Pixels>, mode: ThemeMode, build: impl FnOnce(&mut Window, &mut App) -> AnyView) {
    check_picture(name, draw(size, mode, build));
}

/// Capture a state reached by interacting with the rendered controls.
#[track_caller]
pub fn shot_after(
    name: &str,
    size: Size<Pixels>,
    mode: ThemeMode,
    build: impl FnOnce(&mut Window, &mut App) -> AnyView,
    interact: impl FnOnce(&mut Window, &mut App),
) {
    check_picture(name, draw_after(size, mode, build, Some(interact)));
}

#[track_caller]
fn check_picture(name: &str, picture: Result<RgbaImage>) {
    let done = picture.and_then(|new| {
        // Asked when the test runs: at build time it would be the folder of this crate.
        let folder = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("tests/shots");
        std::fs::create_dir_all(&folder)?;
        let kept = folder.join(format!("{name}.png"));
        if env::var_os("UPDATE_SHOTS").is_some() {
            Ok(new.save(kept)?)
        } else {
            compare(&kept, &new)
        }
    });
    if let Err(problem) = done {
        panic!("{name}: {problem:#}");
    }
}

/// Fails when more than half a percent of the pixels are different. `new` is then saved as `<name>.new.png` next to the
/// `kept` picture, and `<name>.diff.png` shows in red what has changed.
pub fn compare(kept: &Path, new: &RgbaImage) -> Result<()> {
    let [fresh, difference] = ["new.png", "diff.png"].map(|end| kept.with_extension(end));
    let differs = |reason: String| -> Result<()> {
        new.save(&fresh)?;
        Err(std::io::Error::other(format!("{reason}, see {}", fresh.display())).into())
    };
    if !kept.exists() {
        return differs("there is no picture to compare with yet".into());
    }
    let mut map = image::open(kept)?.into_rgba8();
    if map.dimensions() != new.dimensions() {
        return differs(format!(
            "it was {:?} and is {:?} pixels large",
            map.dimensions(),
            new.dimensions()
        ));
    }
    let mut changed = 0;
    for (old, new) in map.pixels_mut().zip(new.pixels()) {
        if old.0.iter().zip(new.0).any(|(a, b)| a.abs_diff(b) > SAME) {
            changed += 1;
            old.0 = [255, 40, 40, 255];
        } else {
            let [r, g, b, _] = old.0;
            old.0 = [r / 4, g / 4, b / 4, 255];
        }
    }
    let share = f64::from(changed) / f64::from(new.width() * new.height()).max(1.0);
    if share <= TOLERANCE {
        return Ok(());
    }
    map.save(difference)?;
    differs(format!("{:.2} % of the pixels have changed", share * 100.0))
}

/// Colours for tests. The real ones come from the engine.
pub fn theme(mode: ThemeMode) -> ThemeSlice {
    ThemeSlice {
        mode,
        accent: Accent::default(),
        tokens: Arc::new(tokens(mode)),
        contrast: 0,
        reduce_motion: true,
        backdrop: None,
    }
}

fn tokens(mode: ThemeMode) -> ThemeTokens {
    let dark = crate::theme::brand();
    match mode {
        ThemeMode::Light => ThemeTokens {
            background: Rgba(0xF6F6F4FF),
            surface: Rgba(0xFFFFFFFF),
            surface_raised: Rgba(0xEDEDEAFF),
            overlay: Rgba(0xFFFFFFFF),
            scrim: Rgba(0x00000066),
            border: Rgba(0xDCDCD7FF),
            border_strong: Rgba(0xB4B4ACFF),
            ink: Rgba(0x17181BFF),
            ink_muted: Rgba(0x4A4D55FF),
            ink_subtle: Rgba(0x686B74FF),
            accent: Rgba(0x8A5A00FF),
            accent_ink: Rgba(0xFFFFFFFF),
            accent_soft: Rgba(0x8A5A0024),
            accent_soft_ink: Rgba(0x4A3000FF),
            positive: Rgba(0x1E7A45FF),
            warning: Rgba(0x8F5300FF),
            danger: Rgba(0xB3261EFF),
            focus: Rgba(0x8A5A00FF),
            selection: Rgba(0x8A5A0040),
            lyric_active: Rgba(0x17181BFF),
            lyric_idle: Rgba(0x686B74FF),
            viz1: Rgba(0x8A5A00FF),
            viz2: Rgba(0xA8442EFF),
            viz3: Rgba(0x2C5FB3FF),
            veil: Rgba(0xF6F6F4B3),
            sheet: Rgba(0xFFFFFFC7),
            sheet_strong: Rgba(0xFFFFFFE0),
            sheet_edge: Rgba(0x17181B1F),
            hover: Rgba(0x17181B14),
            press: Rgba(0x17181B21),
        },
        ThemeMode::Amoled => ThemeTokens {
            background: Rgba(0x000000FF),
            surface: Rgba(0x0B0C0EFF),
            surface_raised: Rgba(0x15171BFF),
            overlay: Rgba(0x15171BFF),
            border: Rgba(0x24272DFF),
            veil: Rgba(0x000000B8),
            sheet: Rgba(0x0B0C0EC7),
            sheet_strong: Rgba(0x0B0C0EE0),
            ..dark
        },
        _ => dark,
    }
}
