//! Preview size changes locally. Only persist the slider when the gesture ends.

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use au_ui_kit::controls::{ButtonVariants as _, Selectable as _, SliderEvent, SliderState, button, slider};
use au_ui_kit::sung_line::LayerMetrics;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, ScrollHandle, Styled as _, Subscription, TestSupportExt as _, Window, div, px, text,
};

use super::metrics::Typography;
use super::page::layout_width;

struct Editor {
    ui: UiCx,
    style: Typography,
    scroll: ScrollHandle,
    standalone: bool,
    slider: Entity<SliderState>,
    _change: Subscription,
}

fn thumb(style: Typography, width: f32, standalone: bool) -> f32 {
    let percent = style.sizes(width, standalone).0 * 100. / f32::from(style.root);
    (percent / 5.).round().clamp(10., 60.) * 5.
}

pub(super) fn open(ui: UiCx, scroll: ScrollHandle, standalone: bool, window: &mut Window, cx: &mut App) {
    let style = Typography::read(&ui.engine.slices().settings.borrow());
    let width = layout_width(&scroll, window);
    let editor = cx.new(|cx| {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(50.)
                .max(300.)
                .step(5.)
                .default_value(thumb(style, width, standalone))
        });
        let change = cx.subscribe(&slider, |editor: &mut Editor, _, event: &SliderEvent, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            let percent = value.end().round() as u16;
            editor.style.scale = Some(percent);
            if matches!(event, SliderEvent::Release(_)) {
                editor.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: SettingKey::Ui("lyrics.scale".into()),
                    value: percent.into(),
                }));
            }
            cx.notify();
        });
        Editor {
            ui,
            style,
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

impl Editor {
    fn reset(&mut self, cx: &mut Context<Self>) {
        for name in [
            "lyrics.scale",
            "lyrics-size",
            "lyrics.bold",
            "lyrics.italic",
            "lyrics.roomy",
        ] {
            let key = SettingKey::Ui(name.into());
            self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Reset { key }));
        }
        self.style = Typography {
            scale: None,
            legacy: 100,
            bold: false,
            italic: false,
            roomy: false,
            ..self.style
        };
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.style;
        let width = layout_width(&self.scroll, window);
        let (size, active) = style.sizes(width, self.standalone);
        let label = match style.scale {
            Some(percent) => t!(
                "lyrics.style-scale",
                scale = format!("{:.2}", f32::from(percent) / 100.),
                size = format!("{size:.1}")
            ),
            None => {
                let value = thumb(style, width, self.standalone);
                if self.slider.read(cx).value().end() != value {
                    self.slider.update(cx, |state, cx| state.set_value(value, window, cx));
                }
                t!("lyrics.style-auto", size = format!("{size:.1}"))
            }
        };
        let spoken = format!("{}: {label}", t!("lyrics.size"));
        let tokens = Tokens::get(cx);
        // Keep the centered dialog and its slider still throughout a drag, even at 300%.
        let largest = LayerMetrics::new(f32::from(style.root) * 3., false, false).main;
        let widest_gap = Typography { roomy: true, ..style }.gap(width, self.standalone);
        let mut preview = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap(px(style.gap(width, self.standalone)))
            .min_h(px((2. * largest + widest_gap + 16.).max(100.)))
            .py(px(8.))
            .rounded(px(12.))
            .bg(tokens.surface_raised);
        if style.bold {
            preview = preview.font_weight(FontWeight::BOLD);
        }
        if style.italic {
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
                    .line_height(px(LayerMetrics::new(font, false, false).main))
                    .text_color(ink)
                    .child(text!(sample)),
            );
        }
        let mut options = div().flex().flex_wrap().gap(px(8.));
        for (name, label, on) in [
            ("lyrics.bold", t!("lyrics.style-bold"), style.bold),
            ("lyrics.italic", t!("lyrics.style-italic"), style.italic),
            ("lyrics.roomy", t!("lyrics.style-roomy"), style.roomy),
        ] {
            options = options.child(button(name, label).selected(on).toggled(on).on_click(cx.listener(
                move |editor, _, _, cx| {
                    let flag = match name {
                        "lyrics.bold" => &mut editor.style.bold,
                        "lyrics.italic" => &mut editor.style.italic,
                        _ => &mut editor.style.roomy,
                    };
                    *flag = !*flag;
                    editor.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                        key: SettingKey::Ui(name.into()),
                        value: (*flag).into(),
                    }));
                    cx.notify();
                },
            )));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(preview)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_between()
                    .child(text!(t!("lyrics.size")))
                    .child(text!(label)),
            )
            .child(slider(&self.slider, spoken).comfortable())
            .child(options)
            .child(
                button("lyrics-reset-style", t!("lyrics.style-reset"))
                    .ghost()
                    .on_click(cx.listener(|editor, _, _, cx| editor.reset(cx))),
            )
    }
}
