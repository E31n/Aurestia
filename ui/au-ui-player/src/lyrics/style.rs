//! Preview size changes locally. Only persist the slider when the gesture ends.

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use au_ui_kit::controls::{ButtonVariants as _, Selectable as _, SliderEvent, SliderState, button, slider};
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, div, px, text,
};

use super::metrics::Typography;

struct Editor {
    ui: UiCx,
    style: Typography,
    width: f32,
    standalone: bool,
    slider: Entity<SliderState>,
    _change: Subscription,
}

fn thumb(style: Typography, width: f32, standalone: bool) -> f32 {
    let percent = style.sizes(width, standalone).0 * 100. / f32::from(style.root);
    (percent / 5.).round().clamp(10., 60.) * 5.
}

pub(super) fn open(ui: UiCx, width: f32, standalone: bool, window: &mut Window, cx: &mut App) {
    let style = Typography::read(&ui.engine.slices().settings.borrow());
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
            width,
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
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let value = thumb(self.style, self.width, self.standalone);
        self.slider.update(cx, |state, cx| state.set_value(value, window, cx));
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.style;
        let size = style.sizes(self.width, self.standalone).0;
        let label = match style.scale {
            Some(percent) => format!("{:.2}× · {size:.1} px", f32::from(percent) / 100.),
            None => t!("lyrics.style-auto").to_string(),
        };
        let mut preview = div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(100.))
            .rounded(px(12.))
            .bg(Tokens::get(cx).surface_raised)
            .text_size(px(size))
            .line_height(px(size * 1.25))
            .overflow_hidden();
        if style.bold {
            preview = preview.font_weight(FontWeight::BOLD);
        }
        if style.italic {
            preview = preview.italic();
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
            .child(preview.child(text!(t!("lyrics.title"))))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(text!(t!("lyrics.size")))
                    .child(text!(label)),
            )
            .child(slider(&self.slider, t!("lyrics.size")).comfortable())
            .child(options)
            .child(
                button("lyrics-reset-style", t!("lyrics.style-reset"))
                    .ghost()
                    .on_click(cx.listener(|editor, _, window, cx| editor.reset(window, cx))),
            )
    }
}
