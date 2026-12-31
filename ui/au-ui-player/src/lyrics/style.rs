//! Preview size changes locally. Only persist the slider when the gesture ends.

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use au_ui_kit::controls::{ButtonVariants as _, Selectable as _, SliderEvent, SliderState, button, slider};
use au_ui_kit::sung_line::{LayerMetrics, LyricFont};
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, ScrollHandle, Styled as _, Subscription, TestSupportExt as _, Window, div, px, text,
};

use super::page::layout_width;
use super::typography::{Layer, STYLE_KEY, Typography};

struct Editor {
    ui: UiCx,
    style: Typography,
    layer: Layer,
    scroll: ScrollHandle,
    standalone: bool,
    slider: Entity<SliderState>,
    _change: Subscription,
}

fn thumb(style: Typography, layer: Layer, width: f32, standalone: bool) -> f32 {
    let percent = style.sizes(layer, width, standalone).0 * 100. / f32::from(style.root);
    ((percent / 5.).round() * 5.).clamp(f32::from(layer.minimum()), 300.)
}

pub(super) fn open(ui: UiCx, scroll: ScrollHandle, standalone: bool, window: &mut Window, cx: &mut App) {
    let style = Typography::read(&ui.engine.slices().settings.borrow());
    let width = layout_width(&scroll, window);
    let editor = cx.new(|cx| {
        let layer = Layer::Original;
        let (slider, change) = size_control(style, layer, width, standalone, cx);
        Editor {
            ui,
            style,
            layer,
            scroll,
            standalone,
            slider,
            _change: change,
        }
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let editor = editor.clone();
        dialog
            .title(t!("lyrics.style"))
            .centered()
            .w(px(400.))
            .content(move |content, _, _| content.child(editor.clone()))
    });
}

fn size_control(
    style: Typography,
    layer: Layer,
    width: f32,
    standalone: bool,
    cx: &mut Context<Editor>,
) -> (Entity<SliderState>, Subscription) {
    let slider = cx.new(|_| {
        SliderState::new()
            .min(f32::from(layer.minimum()))
            .max(300.)
            .step(5.)
            .default_value(thumb(style, layer, width, standalone))
    });
    let change = cx.subscribe(&slider, move |editor, _, event: &SliderEvent, cx| {
        let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
        editor.style.styles.get_mut(layer).scale = Some(value.end().round() as u16);
        if matches!(event, SliderEvent::Release(_)) {
            editor.save();
        }
        cx.notify();
    });
    (slider, change)
}

impl Editor {
    fn save(&self) {
        if let Ok(value) = serde_json::to_value(self.style.styles) {
            self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                key: SettingKey::Ui(STYLE_KEY.into()),
                value,
            }));
        }
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        for name in [
            "lyrics.scale",
            "lyrics-size",
            "lyrics.bold",
            "lyrics.italic",
            "lyrics.roomy",
            STYLE_KEY,
        ] {
            let key = SettingKey::Ui(name.into());
            self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Reset { key }));
        }
        self.style.reset();
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.style;
        let layer = self.layer;
        let selected = style.styles.get(layer);
        let mut layers = div().grid().grid_cols(2).gap(px(6.));
        for (target, id, label) in [
            (Layer::Original, "lyrics-style-original", t!("lyrics.layer-original")),
            (Layer::Reading, "lyrics-style-reading", t!("lyrics.layer-reading")),
            (Layer::Romanized, "lyrics-style-romanized", t!("lyrics.layer-romanized")),
            (
                Layer::Translation,
                "lyrics-style-translation",
                t!("lyrics.layer-translation"),
            ),
        ] {
            let on = target == layer;
            layers = layers.child(
                button(id, label)
                    .w_full()
                    .selected(on)
                    .toggled(on)
                    .on_click(cx.listener(move |editor, _, window, cx| {
                        if editor.layer != target {
                            editor.layer = target;
                            let width = layout_width(&editor.scroll, window);
                            (editor.slider, editor._change) =
                                size_control(editor.style, target, width, editor.standalone, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        let width = layout_width(&self.scroll, window);
        let (size, active) = style.sizes(layer, width, self.standalone);
        let label = match selected.scale {
            Some(percent) => t!(
                "lyrics.style-scale",
                scale = format!("{:.2}", f32::from(percent) / 100.),
                size = format!("{size:.1}")
            ),
            None => {
                let value = thumb(style, layer, width, self.standalone);
                if self.slider.read(cx).value().end() != value {
                    self.slider.update(cx, |state, cx| state.set_value(value, window, cx));
                }
                if size == active {
                    t!("lyrics.style-inherited", size = format!("{size:.1}"))
                } else {
                    t!("lyrics.style-auto", size = format!("{size:.1}"))
                }
            }
        };
        let spoken = format!("{}: {label}", t!("lyrics.size"));
        let tokens = Tokens::get(cx);
        // Keep the centered dialog and its slider still throughout a drag, even at 300%.
        let height = |size, roomy| {
            if layer == Layer::Original {
                LayerMetrics::new(size, false, false).main
            } else {
                LyricFont {
                    size: px(size),
                    bold: selected.bold,
                    italic: selected.italic,
                    roomy,
                }
                .line_height(layer == Layer::Reading)
            }
        };
        let largest = height(f32::from(style.root) * 3., true);
        let (gap, widest_gap) = if layer == Layer::Original {
            (
                style.gap(width, self.standalone),
                super::metrics::line_gap(self.standalone, width) * 1.6,
            )
        } else {
            (0., 0.)
        };
        let mut preview = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap(px(gap))
            .min_h(px((2. * largest + widest_gap + 16.).max(100.)))
            .py(px(8.))
            .rounded(px(12.))
            .bg(tokens.surface_raised);
        if selected.bold {
            preview = preview.font_weight(FontWeight::BOLD);
        }
        if selected.italic {
            preview = preview.italic();
        }
        for (id, sample, font, ink) in [
            (
                "lyrics-preview-first",
                t!("lyrics.style-first"),
                size,
                tokens.lyric_idle,
            ),
            (
                "lyrics-preview-second",
                t!("lyrics.style-second"),
                active,
                tokens.lyric_active,
            ),
        ] {
            preview = preview.child(
                div()
                    .id(id)
                    .test_support()
                    .text_size(px(font))
                    .line_height(px(height(font, selected.roomy)))
                    .text_color(ink)
                    .child(text!(sample)),
            );
        }
        let mut options = div().flex().flex_wrap().gap(px(8.));
        for (name, label, on) in [
            ("lyrics.bold", t!("lyrics.style-bold"), selected.bold),
            ("lyrics.italic", t!("lyrics.style-italic"), selected.italic),
            ("lyrics.roomy", t!("lyrics.style-roomy"), selected.roomy),
        ] {
            options = options.child(button(name, label).selected(on).toggled(on).on_click(cx.listener(
                move |editor, _, _, cx| {
                    let selected = editor.style.styles.get_mut(layer);
                    let flag = match name {
                        "lyrics.bold" => &mut selected.bold,
                        "lyrics.italic" => &mut selected.italic,
                        _ => &mut selected.roomy,
                    };
                    *flag = !*flag;
                    editor.save();
                    cx.notify();
                },
            )));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(layers)
            .child(preview)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_between()
                    .child(text!(t!("lyrics.size")))
                    .child(text!(label)),
            )
            .child(
                div()
                    .id("lyrics-style-slider")
                    .test_support()
                    .min_w_0()
                    .child(slider(&self.slider, spoken).comfortable()),
            )
            .child(options)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_between()
                    .child(
                        button("lyrics-reset-layer", t!("lyrics.style-reset-layer"))
                            .ghost()
                            .on_click(cx.listener(move |editor, _, _, cx| {
                                *editor.style.styles.get_mut(layer) = Default::default();
                                editor.save();
                                cx.notify();
                            })),
                    )
                    .child(
                        button("lyrics-reset-style", t!("lyrics.style-reset"))
                            .ghost()
                            .on_click(cx.listener(|editor, _, _, cx| editor.reset(cx))),
                    ),
            )
    }
}
