#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{Intent, PlaybackIntent, SettingKey, SettingsIntent, SettingsSlice};
use au_testkit::FakeEngine;
use au_ui_kit::{Nav, UiCx, home};
use au_ui_shell::mini::{Mini, options, remember};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext, Bounds, Modifiers, TestAppContext, WindowBounds, WindowKind, point, px, size};

#[gpui_kit::test]
fn mini_player_remembers_its_place(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let ui = cx.update(|cx| UiCx { engine: engine.clone(), nav: Nav::new(home(), cx) });
    let origin = point(px(80.0), px(104.0));
    remember(engine.as_ref(), origin);
    let intents = engine.intents();
    let [Intent::Settings(SettingsIntent::Set { key, value })] = intents.as_slice() else {
        panic!("expected one saved position");
    };
    assert_eq!(key, &SettingKey::Ui("mini".into()));
    engine.set_settings(SettingsSlice {
        values: Arc::new([(key.clone(), value.clone())].into()),
        ..Default::default()
    });
    for (tiny, width, height) in [(false, 320.0, 96.0), (true, 240.0, 56.0)] {
        let options = cx.update(|cx| options(&ui, tiny, cx));
        assert_eq!(options.kind, WindowKind::PopUp);
        assert!(!options.is_resizable);
        assert_eq!(options.window_bounds, Some(WindowBounds::Windowed(Bounds::new(origin, size(px(width), px(height))))));
    }
}

#[gpui_kit::test]
fn tiny_transport_dispatches_playback(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let engine = FakeEngine::new();
    let ui = cx.update(|cx| UiCx { engine: engine.clone(), nav: Nav::new(home(), cx) });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let bar = cx.new(|cx| Mini::new(ui, true, window, cx));
        Root::new(bar, window, cx)
    });
    cx.simulate_resize(size(px(240.0), px(56.0)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    for id in ["mini-previous", "mini-play", "mini-next"] {
        let center = cx.update(|window, _| window.find(id).bounds().center());
        cx.simulate_click(center, Modifiers::none());
    }
    let controls: Vec<_> = engine.intents().into_iter().filter_map(|intent| match intent {
        Intent::Playback(play) => Some(play),
        _ => None,
    }).collect();
    assert_eq!(controls, [PlaybackIntent::Previous, PlaybackIntent::Toggle, PlaybackIntent::Next]);
}
