use au_contracts::engine::{Intent, WidgetIntent};
use au_contracts::ids::TrackId;
use au_contracts::widget::{Bind, ButtonLook};
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, IconSized as _, button, icon_button};
use au_ui_kit::{IconName, colour, t};
use gpui_kit::component::{Icon, button::Button};
use gpui_kit::{ClickEvent, Div, Hsla, ParentElement as _, SharedString, Styled as _, div};

use super::bindings;
use super::render::Part;

impl Part {
    pub fn press(&self, hold: bool) {
        let c = &self.data.node.common;
        let id = if hold {
            c.hold.as_ref()
        } else {
            c.press.as_ref().or(c.hold.as_ref())
        };
        if let Some(node) = id {
            self.ui.engine.dispatch(Intent::Widget(WidgetIntent::Press {
                instance: self.data.style.instance.clone(),
                node: node.clone(),
            }));
        }
    }

    pub fn button(&self, icon: Option<&str>, text: Option<&str>, look: ButtonLook) -> Button {
        let skin = &self.data.style;
        let label = super::label(&self.data.node)
            .map(SharedString::from)
            .or_else(|| icon.map(SharedString::from))
            .unwrap_or_else(|| t!("blocks.action"));
        let icon = icon.and_then(IconName::from_name);
        let mut control = match (text, icon) {
            (Some(text), Some(icon)) => button("button", text).icon(Icon::new(icon)),
            (Some(text), None) => button("button", text),
            (None, icon) => icon_button("button", icon.unwrap_or(IconName::MusicNote), label.clone())
                .sized(skin.px(4.), skin.px(2.25)),
        }
        .accessibility_label(label);
        control = match look {
            ButtonLook::Filled => control
                .primary()
                .bg(colour(skin.look.accent))
                .text_color(colour(skin.look.accent_ink)),
            ButtonLook::Soft => control
                .ghost()
                .bg(skin.tokens.accent_soft_fill())
                .text_color(skin.tokens.accent_soft_ink),
            _ => control.ghost().text_color(colour(skin.look.ink)),
        };
        let ui = self.ui.clone();
        let instance = skin.instance.clone();
        let common = &self.data.node.common;
        let id = common.press.clone().or_else(|| common.hold.clone());
        // Pointer gestures (including long presses) belong to the stage.
        control.on_click(move |e, _, cx| {
            if matches!(e, ClickEvent::Keyboard(_))
                && let Some(node) = &id
            {
                ui.engine.dispatch(Intent::Widget(WidgetIntent::Press {
                    instance: instance.clone(),
                    node: node.clone(),
                }));
                cx.stop_propagation();
            }
        })
    }

    pub fn toggle(&self, of: &Bind, name: Option<&str>, color: Hsla) -> Button {
        let ui = self.ui.clone();
        let skin = &self.data.style;
        let widget = skin.widget.clone();
        let enabled = bindings::permitted(ui.engine.as_ref(), &widget, of);
        let on = bindings::on(ui.engine.as_ref(), of);
        let label = self
            .data
            .node
            .common
            .label
            .clone()
            .map(SharedString::from)
            .unwrap_or_else(|| bindings::label(of));
        let default = match of {
            Bind::Shuffle => "shuffle",
            Bind::Repeat => "repeat",
            Bind::Liked => "heart",
            Bind::Muted => "volume-cross",
            Bind::Eq => "tuning",
            Bind::Autoplay => "play",
            _ => "music-note",
        };
        let icon = IconName::from_name(name.unwrap_or(default)).unwrap_or(IconName::MusicNote);
        let of = of.clone();
        icon_button("toggle", icon, label)
            .sized(skin.px(4.), skin.px(2.25))
            .toggled(on)
            .disabled(!enabled)
            .text_color(if on { color } else { colour(skin.look.ink_muted) })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                bindings::toggle(ui.engine.as_ref(), &widget, &of);
            })
    }

    pub fn stars(&self, value: u8, track: Option<TrackId>) -> Div {
        let skin = &self.data.style;
        let enabled = bindings::granted(self.ui.engine.as_ref(), &skin.widget, "library");
        let icon = IconName::from_name("star").unwrap_or(IconName::MusicNote);
        div().flex().items_center().children((1_u8..=5).map(|rating| {
            let ui = self.ui.clone();
            let widget = skin.widget.clone();
            let label = t!("blocks.rate", count = i32::from(rating));
            let ink = if rating <= value {
                skin.look.accent
            } else {
                skin.look.ink_muted
            };
            icon_button(("rating", usize::from(rating)), icon, label)
                .sized(skin.px(3.), skin.px(2.25))
                .text_color(colour(ink))
                .disabled(!enabled)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    bindings::rate(ui.engine.as_ref(), &widget, track, rating);
                })
        }))
    }
}
