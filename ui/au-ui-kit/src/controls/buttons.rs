use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, Size};
use gpui_kit::{App, ClickEvent, ElementId, IntoElement, Pixels, RenderOnce, SharedString, Styled, Window, px};

use crate::icons::IconName;
use crate::theme::Tokens;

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
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = Tokens::get(cx);
        let colour = if self.on { tokens.accent } else { tokens.ink_muted };
        let button_size = self.size.unwrap_or(px(32.0));
        let icon_px = self.icon_size.unwrap_or(px(18.0));
        let mut button = icon_button(self.id, self.icon, self.label)
            .sized(button_size, icon_px)
            .toggled(self.on)
            .text_color(colour);
        if let Some(press) = self.press {
            button = button.on_click(move |event, window, cx| press(event, window, cx));
        }
        button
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
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = Tokens::get(cx);
        let mut button = Button::new(self.id)
            .label(self.label)
            .small()
            .outline()
            .rounded(px(999.0))
            .toggled(self.on);
        if !self.on {
            button = button.bg(tokens.surface_raised);
        } else {
            button = button
                .bg(tokens.accent_soft)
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
