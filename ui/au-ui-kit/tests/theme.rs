#![cfg(not(target_family = "wasm"))]
use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::engine::{SettingKey, SettingsSlice};
use au_contracts::home::Accent;
use au_contracts::ids::CoverId;
use au_contracts::theme::{Rgba, ThemeMode};
use au_ui_kit::backdrop::{self, ColorStyle};
use au_ui_kit::testing::theme;
use au_ui_kit::{Tokens, set_gradient, set_theme};
use gpui_kit::TestAppContext;
use serde_json::json;

#[test]
fn legacy_style_is_used_only_until_appearance_has_a_choice() {
    let mut values = BTreeMap::from([(SettingKey::Ui("visualizer".into()), json!({"colorStyle":"expressive"}))]);
    let mut settings = SettingsSlice {
        values: Arc::new(values.clone()),
        ..SettingsSlice::default()
    };
    assert_eq!(Tokens::preferred_style(&settings), ColorStyle::Expressive);
    for style in ColorStyle::ALL {
        values.insert(SettingKey::Ui("appearance.colorStyle".into()), json!(style.name()));
        settings.values = Arc::new(values.clone());
        assert_eq!(Tokens::preferred_style(&settings), style);
    }
}

#[gpui_kit::test]
fn the_shell_and_halo_share_the_scheme_but_pale_covers_keep_pale_rings(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        let mut slice = theme(ThemeMode::Dark);
        slice.backdrop = Some(CoverId(1));
        Tokens::set_color_style(ColorStyle::Expressive, cx);
        set_theme(&slice, cx);
        backdrop::set_image_rgba(CoverId(1), 4, 4, [247, 246, 245, 255].repeat(16), cx);
        let expressive = *Tokens::get(cx);
        let [a, b, c, front] = backdrop::visualizer_colors(ColorStyle::Expressive, cx);
        assert_eq!(front, expressive.ink);
        assert!(expressive.accent.s > 0.25);
        assert!([a, b, c].iter().all(|color| color.s < 0.15));
        assert_ne!(a, b);
        set_gradient(false, cx);
        assert!(!Tokens::get(cx).gradient_enabled());
        let [first, middle, last, _] = backdrop::visualizer_colors(ColorStyle::Expressive, cx);
        assert_eq!([first, middle, last], [first; 3]);
        Tokens::set_color_style(ColorStyle::Mono, cx);
        let mono = Tokens::get(cx);
        assert_ne!(mono.accent, expressive.accent);
        assert!(mono.accent.s < 0.01 && mono.ink.s < 0.01);
        assert!(!mono.gradient_enabled());
        slice.accent = Accent::Fixed {
            color: Rgba(0xb32aaaff),
        };
        slice.mode = ThemeMode::Amoled;
        set_theme(&slice, cx);
        Tokens::set_color_style(ColorStyle::Vibrant, cx);
        assert_eq!(Tokens::get(cx).background.l, 0.);
        assert!(Tokens::get(cx).accent.s > 0.25);
        slice.accent = Accent::Neutral;
        set_theme(&slice, cx);
        assert!(Tokens::get(cx).accent.s < 0.01);
    });
}
