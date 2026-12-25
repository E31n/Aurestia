//! Paint the real first page with an empty profile and no display or sound device.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use au_audio::output::NullSink;
use au_engine::compose::desktop::{install_crypto_provider, with_sink};
use au_platform::paths::Paths;
use au_platform::runtime::TokioRuntime;
use au_ui_kit::Assets;
use au_ui_shell::window::DEFAULT_SIZE;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, HeadlessAppContext, Result};
use gpui_renderer_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};

use super::{first_frame, run_on, window};

#[test]
fn cold_start_budget() -> Result<()> {
    let profile = tempfile::tempdir()?;
    let paths = Paths::portable(profile.path());
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();
    let started = Instant::now();
    install_crypto_provider();
    let rt = TokioRuntime::new()?;
    let sink = NullSink::new(rt.clone());
    let app = Arc::new(run_on(rt.as_ref(), with_sink(paths, rt.clone(), Box::new(sink))).blocking_recv()??);
    let text = Arc::new(CosmicTextSystem::new_without_system_fonts(au_ui_kit::FONT));
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(Assets), || {
        Ok(Some(Box::new(WgpuHeadlessRenderer::new()?)))
    });
    // Use the kit's fallback for platform font names without relying on installed fonts.
    let fallback = Cow::Borrowed(include_bytes!("../../../ui/au-ui-kit/tests/fonts/NotoSans-Regular.ttf").as_slice());
    cx.update(|cx| cx.text_system().add_fonts(vec![fallback]))?;
    let ui = cx.update(|cx| window::init(app.clone(), cx));
    let handle = cx.open_window(DEFAULT_SIZE, |window, cx| {
        let content = window::content(ui, app.clone(), window, cx);
        cx.new(|cx| Root::new(content, window, cx))
    })?;
    // Opening a headless window draws its first scene synchronously. Read it back to verify that it painted.
    let elapsed = first_frame(started);
    assert_eq!(au_ui_kit::t!("desktop.choose").as_str(), "Choose a music folder");
    let pixels = cx.capture_screenshot(handle.into())?;
    assert!(pixels.pixels().any(|pixel| *pixel != pixels[(0, 0)]));
    drop(cx);
    run_on(rt.as_ref(), async move { app.shutdown().await }).blocking_recv()?;
    if !cfg!(debug_assertions) {
        assert!(elapsed <= Duration::from_secs(2), "first frame after {elapsed:?}");
    }
    Ok(())
}
