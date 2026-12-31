use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::{Icon, Sizable, Size};
use gpui_kit::{
    App, ClickEvent, Div, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, RenderOnce, SharedString, Stateful, StatefulInteractiveElement as _, Styled, Window,
    div, px,
};

use crate::icons::IconName;
use crate::motion::{Category, Preset, spring_with_travel};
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
        .key_context("AuButton")
        .ghost()
        .icon(Icon::new(icon))
        .sized(px(32.0), px(18.0))
        .accessibility_label(label.clone())
        .tooltip(label)
}

/// With words. `.primary()` is for the one thing this place is about.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).key_context("AuButton").label(label)
}

/// Downloads and Settings share the same confirmation and protected-file semantics.
pub fn clear_playback_cache_button(id: &'static str, ui: &crate::UiCx) -> Button {
    use crate::t;
    use au_contracts::engine::{DownloadIntent, Intent};
    use gpui_kit::component::WindowExt as _;
    let engine = ui.engine.clone();
    button(id, t!("settings.storage.clear-action")).on_click(move |_, window, cx| {
        let engine = engine.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let engine = engine.clone();
            alert
                .title(t!("settings.storage.clear-title"))
                .description(t!("settings.storage.clear-confirm"))
                .confirm()
                .ok_text(t!("settings.storage.clear-action"))
                .cancel_text(t!("settings.storage.clear-cancel"))
                .on_ok(move |_, _, _| {
                    engine.dispatch(Intent::Download(DownloadIntent::ClearPlaybackCache));
                    true
                })
        });
    })
}

pub fn hover_response(
    id: ElementId,
    window: &mut Window,
    cx: &mut App,
) -> (f32, impl Fn(&bool, &mut Window, &mut App) + use<>) {
    let hovered = window.use_keyed_state(id.clone(), cx, |_, _| false);
    let amount = Category::Hover
        .spring((id, "hover"), *hovered.read(cx), Preset::Snappy, window, cx)
        .0
        .clamp(0.0, 1.0);
    (amount, move |over: &bool, _: &mut Window, cx: &mut App| {
        hovered.update(cx, |value, cx| {
            if *value != *over {
                *value = *over;
                cx.notify();
            }
        });
    })
}

/// Fade a row's hover background without changing its layout, focus or click target.
pub fn hover_background(row: gpui_kit::base::ObservedElement<Stateful<Div>>, color: Hsla) -> impl IntoElement {
    HoverBackground { row, color }
}

#[derive(IntoElement)]
struct HoverBackground {
    row: gpui_kit::base::ObservedElement<Stateful<Div>>,
    color: Hsla,
}

impl RenderOnce for HoverBackground {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(id) = gpui_kit::Element::id(&self.row) else {
            return self.row;
        };
        let (amount, update) = hover_response(id, window, cx);
        self.row.bg(self.color.opacity(amount)).on_hover(update)
    }
}

/// Keep navigation's hit targets and selected semantics immediate while the highlight changes hands.
pub fn navigation_button<I: Into<ElementId>>(
    id: I,
    button: Button,
    selected: bool,
    tokens: &Tokens,
) -> impl IntoElement + use<I> {
    NavigationButton {
        id: id.into(),
        button,
        selected,
        tokens: *tokens,
    }
}

#[derive(IntoElement)]
struct NavigationButton {
    id: ElementId,
    button: Button,
    selected: bool,
    tokens: Tokens,
}

fn navigation_fill(tokens: &Tokens, selected: bool, amount: f32, hover: f32) -> gpui_kit::Background {
    if selected {
        tokens.accent_soft_fill()
    } else if amount > 0.001 {
        tokens.accent_soft_fill().opacity(amount)
    } else {
        tokens.hover.opacity(hover).into()
    }
}

impl RenderOnce for NavigationButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (hover, update) = hover_response(self.id.clone(), window, cx);
        // On selection, latch the accent immediately. On deselection, change
        // only its opacity: mixing toward a transparent hover colour also
        // interpolates its RGB, which produces a grey flash in the middle.
        let amount = spring_with_travel(
            (self.id.clone(), "highlight"),
            self.selected,
            Preset::Snappy,
            !self.selected && Category::Navigation.enabled(cx),
            window,
            cx,
        )
        .0
        .clamp(0., 1.);
        let background = navigation_fill(&self.tokens, self.selected, amount, hover);
        let style = ButtonCustomVariant::new(cx).foreground(if self.selected {
            self.tokens.accent_soft_ink
        } else {
            self.tokens.ink_muted
        });
        // Buttons with tooltips already own the single native hover listener.
        div()
            .id(ElementId::NamedChild(self.id.into(), "motion-hitbox".into()))
            .flex()
            .min_w_0()
            .flex_shrink_0()
            .rounded(px(10.))
            .bg(background)
            .on_hover(update)
            .child(self.button.custom(style).bg(self.tokens.hover.opacity(0.)))
    }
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
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| (false, false));
        let (over, pressed) = *state.read(cx);
        let respond = |event: bool, category: Category, channel: &'static str, window: &mut Window, cx: &mut App| {
            let travel = category.enabled(cx);
            spring_with_travel(
                (self.id.clone(), channel),
                event && travel,
                Preset::Snappy,
                travel,
                window,
                cx,
            )
            .0
        };
        let hover_size = respond(over, Category::Hover, "icon-hover", window, cx);
        let press_size = respond(pressed, Category::Controls, "icon-press", window, cx);
        let scale = 1.0 + 0.08 * hover_size - 0.16 * press_size;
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
            .child(self.button.sized(self.size, self.icon * scale))
            .on_hover(move |over, _, cx| hover((*over, false), cx))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| down((true, true), cx))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| up((true, false), cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| set((false, false), cx))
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
    focus: Option<FocusHandle>,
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
        focus: None,
        press: None,
    }
}

impl IconToggle {
    /// Let the panel opened by this toggle return focus to its button.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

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
        let amount = Category::Controls
            .spring((self.id.clone(), "toggle"), self.on, Preset::Snappy, window, cx)
            .0
            .clamp(0.0, 1.0);
        let tokens = Tokens::get(cx);
        let colour = mix(tokens.ink_muted, tokens.accent, amount);
        let button_size = self.size.unwrap_or(px(32.0));
        let icon_px = self.icon_size.unwrap_or(px(18.0));
        let mut button = icon_button(self.id.clone(), self.icon, self.label)
            .toggled(self.on)
            .text_color(colour);
        if let Some(handle) = self.focus {
            button = button.track_focus(&handle);
        }
        if tokens.gradient_enabled() && amount > 0. {
            button = button.bg(tokens.accent_fill().opacity(0.12 * amount));
        }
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
        let amount = Category::Controls
            .spring((self.id.clone(), "chip"), self.on, Preset::Snappy, window, cx)
            .0
            .clamp(0.0, 1.0);
        let tokens = Tokens::get(cx);
        let mut button = button(self.id, self.label)
            .small()
            .outline()
            .rounded(px(999.0))
            .toggled(self.on)
            .bg(tokens.soft_over(tokens.surface_raised, amount));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_never_flashes_hover_and_departing_keeps_both_accent_hues() {
        let tokens = Tokens::from(&crate::theme::brand());
        let accent = tokens.accent_soft_fill();
        for hover in [0., 0.5, 1.] {
            for progress in [1., 0.7, 0.4, 0.05] {
                assert_eq!(navigation_fill(&tokens, true, progress, hover), accent);
                assert_eq!(
                    navigation_fill(&tokens, false, progress, hover),
                    accent.opacity(progress)
                );
            }
            assert_eq!(
                navigation_fill(&tokens, false, 0., hover),
                gpui_kit::Background::from(tokens.hover.opacity(hover))
            );
        }
    }
}
