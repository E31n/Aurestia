use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, Size};
use gpui_kit::{
    AnimationExt as _, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::icons::IconName;
use crate::motion::{Preset, spring};
use crate::theme::{Tokens, mix};

type OnPress = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// An icon that is only known by its name, like the ones in a layout: `heart`, `skip-next`. For all others there is
/// [`IconName`].
pub fn icon(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

/// How large a button that is only an icon is, and how large its icon.
pub trait IconSized {
    fn sized(self, button: Pixels, icon: Pixels) -> Self;
}

impl IconSized for Button {
    /// The button of `gpui-component` ignores the size of its icon and draws it at three quarters of its own. So it is
    /// told a size that gives the icon we want, and gets its real one as a style.
    fn sized(self, button: Pixels, icon: Pixels) -> Self {
        self.with_size(Size::Size(icon / 0.75)).size(button)
    }
}

/// Only an icon. `label` is what it does: a screen reader says it, and it appears when the mouse rests there.
pub fn icon_button(id: impl Into<ElementId>, icon: IconName, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .ghost()
        .icon(Icon::new(icon))
        .sized(px(32.0), px(18.0))
        .accessibility_label(label.clone())
        .tooltip(label)
}

/// With words. `.primary()` is for the one thing this place is about.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).label(label)
}

/// Keep navigation's hit targets and selected semantics immediate while the highlight changes hands.
pub fn navigation_button<I: Into<ElementId>>(
    id: I,
    button: Button,
    selected: bool,
    tokens: &Tokens,
) -> impl IntoElement + use<I> {
    let accent = tokens.accent_soft;
    let target = if selected { 1.0 } else { 0.0 };
    button.with_spring(id, Preset::Snappy.toward(target), move |button, amount| {
        if amount <= 0.0 && !selected {
            button
        } else {
            button.bg(accent.opacity(amount))
        }
    })
}

#[derive(IntoElement)]
struct MovingIcon {
    id: ElementId,
    button: Button,
    size: Pixels,
    icon: Pixels,
}

/// For active icon buttons. Only the glyph moves, so pressing never changes the hitbox.
pub fn moving_icon(id: impl Into<ElementId>, button: Button, size: Pixels, icon: Pixels) -> impl IntoElement {
    MovingIcon {
        id: id.into(),
        button,
        size,
        icon,
    }
}

impl RenderOnce for MovingIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if cx.reduce_motion() {
            return self.button.sized(self.size, self.icon).into_any_element();
        }
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| 0.0_f32);
        let target = *state.read(cx);
        let emphasis = spring((self.id.clone(), "icon-size"), target, Preset::Snappy, window, cx);
        let set = move |value, cx: &mut App| {
            if *state.read(cx) != value {
                state.update(cx, |current, cx| {
                    *current = value;
                    cx.notify();
                });
            }
        };
        let hover = set.clone();
        let down = set.clone();
        let up = set.clone();
        // Button owns its hover listener. Let the fixed-size parent observe the pointer.
        div()
            .id(self.id)
            .size(self.size)
            .flex_shrink_0()
            .child(self.button.sized(self.size, self.icon * (1.0 + 0.07 * emphasis)))
            .on_hover(move |over, _, cx| hover(if *over { 1.0 } else { 0.0 }, cx))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| down(-1.5, cx))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| up(1.0, cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| set(0.0, cx))
            .into_any_element()
    }
}

/// An [`icon_button`] that is on or off, like "like" or "shuffle". On, it has the accent colour.
#[derive(IntoElement)]
pub struct IconToggle {
    id: ElementId,
    icon: IconName,
    label: SharedString,
    on: bool,
    size: Option<Pixels>,
    icon_size: Option<Pixels>,
    press: Option<OnPress>,
}

/// `label` names what is on or off. It stays the same: that it is on is read out separately.
pub fn icon_toggle(id: impl Into<ElementId>, icon: IconName, label: impl Into<SharedString>, on: bool) -> IconToggle {
    IconToggle {
        id: id.into(),
        icon,
        label: label.into(),
        on,
        size: None,
        icon_size: None,
        press: None,
    }
}

impl IconToggle {
    pub fn with_size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    pub fn icon_size(mut self, size: Pixels) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn on_click(mut self, press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.press = Some(Rc::new(press));
        self
    }
}

impl RenderOnce for IconToggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let amount = spring((self.id.clone(), "toggle"), self.on, Preset::Snappy, window, cx)
            .0
            .clamp(0.0, 1.0);
        let tokens = Tokens::get(cx);
        let colour = mix(tokens.ink_muted, tokens.accent, amount);
        let button_size = self.size.unwrap_or(px(32.0));
        let icon_px = self.icon_size.unwrap_or(px(18.0));
        let mut button = icon_button(self.id.clone(), self.icon, self.label)
            .toggled(self.on)
            .text_color(colour);
        if let Some(press) = self.press {
            button = button.on_click(move |event, window, cx| press(event, window, cx));
        }
        moving_icon(
            ElementId::NamedChild(self.id.into(), "pointer".into()),
            button,
            button_size,
            icon_px,
        )
    }
}

/// A small round button with words that is on or off, like a filter or a genre.
#[derive(IntoElement)]
pub struct Chip {
    id: ElementId,
    label: SharedString,
    on: bool,
    press: Option<OnPress>,
}

pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Chip {
    Chip {
        id: id.into(),
        label: label.into(),
        on,
        press: None,
    }
}

impl Chip {
    pub fn on_click(mut self, press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.press = Some(Rc::new(press));
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let amount = spring((self.id.clone(), "chip"), self.on, Preset::Snappy, window, cx)
            .0
            .clamp(0.0, 1.0);
        let tokens = Tokens::get(cx);
        let mut button = Button::new(self.id)
            .label(self.label)
            .small()
            .outline()
            .rounded(px(999.0))
            .toggled(self.on)
            .bg(mix(tokens.surface_raised, tokens.accent_soft, amount));
        if self.on {
            button = button
                .border_color(if tokens.lined() {
                    tokens.accent
                } else {
                    tokens.accent_soft
                })
                .text_color(tokens.accent_soft_ink);
        }
        if let Some(press) = self.press {
            button = button.on_click(move |event, window, cx| press(event, window, cx));
        }
        button
    }
}
