use au_ui_kit::{IconName, Tokens, controls::field, t};
use gpui_kit::component::{Icon, tooltip::Tooltip};
use gpui_kit::{
    AccessibleAction, AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, text,
};

use super::{Action, BoxPx, Cluster};
use crate::{StageArea, area::at, stage::Stage};

pub(super) struct Pill {
    id: String,
    label: Option<SharedString>,
    value: SharedString,
    spoken: SharedString,
    pub(super) action: Action,
    checked: Option<bool>,
    swatch: Option<Hsla>,
    icon: Option<IconName>,
    compact: bool,
    steps: Option<[Action; 2]>,
    joined: bool,
    heading: bool,
    pub(super) new_row: bool,
    pub(super) limit: Option<Pixels>,
}

impl Pill {
    pub(super) fn new(id: impl Into<String>, value: impl Into<SharedString>, action: Action) -> Self {
        let value = value.into();
        Self {
            id: format!("tile-setting-{}", id.into()),
            spoken: value.clone(),
            value,
            action,
            label: None,
            checked: None,
            swatch: None,
            icon: None,
            compact: false,
            steps: None,
            joined: false,
            heading: false,
            new_row: false,
            limit: None,
        }
    }

    /// Words at the beginning of a row, not something to press.
    pub(super) fn heading(id: &str, words: SharedString) -> Self {
        let mut pill = Self::new(id, words, Action::Quiet);
        pill.heading = true;
        pill.new_row = true;
        pill
    }

    pub(super) fn label(mut self, label: &str) -> Self {
        self.label = Some(label.to_owned().into());
        self.spoken = format!("{label} {}", self.value).into();
        self
    }

    pub(super) fn spoken(mut self, label: SharedString) -> Self {
        self.spoken = label;
        self
    }

    pub(super) fn stepper(mut self, decrease: Action, increase: Action) -> Self {
        self.steps = Some([decrease, increase]);
        self
    }

    // Wrap a number as one pill, then give its two ends their own touch targets.
    pub(super) fn place(mut self, b: BoxPx, visible: &mut Vec<(BoxPx, Self)>) {
        let Some([decrease, increase]) = self.steps.take() else {
            visible.push((b, self));
            return;
        };
        let edge = px(34.).min(b.size.width / 3.);
        let name = self.label.as_deref().unwrap_or_default();
        let mut minus = Self::new("minus", t!("tile_settings.minus"), decrease)
            .spoken(t!("tile_settings.decrease", name = name))
            .compact();
        let mut plus = Self::new("plus", t!("tile_settings.plus"), increase)
            .spoken(t!("tile_settings.increase", name = name))
            .compact();
        minus.id = format!("{}-minus", self.id);
        plus.id = format!("{}-plus", self.id);
        minus.joined = true;
        plus.joined = true;
        self.joined = true;
        let mut side = b;
        side.size.width = edge;
        visible.push((side, minus));
        let mut middle = b;
        middle.origin.x += edge;
        middle.size.width -= edge * 2.;
        visible.push((middle, self));
        side.origin.x = b.right() - edge;
        visible.push((side, plus));
    }

    pub(super) fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub(super) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self.compact()
    }

    pub(super) fn swatch(mut self, color: Hsla) -> Self {
        self.swatch = Some(color);
        self.compact()
    }

    pub(super) fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub(super) fn width(&self) -> Pixels {
        let letters = |words: &str| words.chars().count() as f32 * 7.5;
        let width = if self.compact {
            34.
        } else if matches!(self.action, Action::Input) {
            224.
        } else if self.heading {
            letters(&self.value).max(64.)
        } else {
            let label = self.label.as_ref().map_or(0., |l| letters(l) + 6.);
            let check = if self.checked.is_some() { 16. } else { 0. };
            (24. + label + letters(&self.value) + check).clamp(44., 260.)
        };
        let extra = if self.steps.is_some() { 68. } else { 0. };
        px(width + extra).min(self.limit.unwrap_or(px(420.)))
    }
}

impl Stage {
    pub(crate) fn draw_settings(
        &mut self,
        area: &StageArea,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(mut s) = self.editor.settings.take() else {
            return Vec::new();
        };
        let tiles = self.selection();
        if !self.editor.loose || self.editor.selected != s.ids || tiles.is_empty() {
            return Vec::new();
        }
        let avoid = area
            .tiles
            .iter()
            .filter(|p| s.ids.contains(&p.id))
            .map(|p| p.bounds)
            .collect::<Vec<_>>();
        let pills = s.pills(&tiles, &self.fields(&tiles), &self.ui, cx);
        s.place(pills, self.editor.viewport, &avoid);
        if s.visible.is_empty() {
            return Vec::new();
        }
        let elements = s.draw(self.editor.viewport, window, cx);
        self.editor.settings = Some(s);
        elements
    }
}

impl Cluster {
    fn draw(&self, view: super::BoxPx, window: &Window, cx: &mut Context<Stage>) -> Vec<AnyElement> {
        let t = *Tokens::get(cx);
        let mut elements = Vec::new();
        let chip = t.ink.opacity(0.08);
        if let Some(plate) = self.plate {
            let mut plate = at(plate, view)
                .rounded(px(18.))
                .shadow_lg()
                .bg(t.surface_raised.opacity(1.));
            if t.lined() {
                plate = plate.border_1().border_color(t.border);
            }
            elements.push(plate.into_any_element());
        }
        for (b, pill) in &self.visible {
            if pill.joined && !pill.compact {
                let mut whole = *b;
                let edge = px(34.).min(b.size.width);
                whole.origin.x -= edge;
                whole.size.width += edge * 2.;
                elements.push(at(whole, view).rounded(px(12.)).bg(chip).into_any_element());
            }
        }
        for (i, (b, pill)) in self.visible.iter().enumerate() {
            let mut base = at(*b, view)
                .debug_selector(|| pill.id.clone())
                .flex()
                .items_center()
                .gap(px(5.))
                .rounded(px(12.))
                .text_size(px(13.))
                .text_color(t.ink);
            if !pill.heading {
                base = base.justify_center();
                if !pill.joined && pill.swatch.is_none() {
                    base = base.bg(chip);
                }
            }
            if matches!(pill.action, Action::Input)
                && let Some(entry) = &self.input
            {
                let input = field(&entry.state, pill.spoken.clone())
                    .id("tile-setting-edit")
                    .quiet()
                    .w_full()
                    .h(px(34.))
                    .rounded(px(12.))
                    .text_size(px(13.));
                elements.push(base.child(input).into_any_element());
                continue;
            }
            let quiet = matches!(pill.action, Action::Quiet);
            let current = self.index == i
                && self.input.as_ref().is_none_or(|e| {
                    use gpui_kit::Focusable as _;
                    !e.state.focus_handle(cx).is_focused(window)
                });
            if current {
                base = base.child(
                    div()
                        .absolute()
                        .bottom(px(2.))
                        .w(px(14.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(t.focus),
                );
            }
            if let Some(color) = pill.swatch {
                base = base.rounded_full().child(div().size(px(24.)).rounded_full().bg(color));
            } else if let Some(icon) = pill.icon {
                base = base.child(Icon::new(icon).size(px(18.)));
            } else {
                if let Some(label) = &pill.label {
                    base = base.child(
                        div()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(t.ink_muted)
                            .child(text!(label.clone())),
                    );
                }
                base = base.child(
                    div()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_color(if quiet && (pill.compact || !pill.joined) {
                            t.ink_muted
                        } else {
                            t.ink
                        })
                        .child(text!(pill.value.clone())),
                );
            }
            if pill.checked == Some(true) {
                let mut check = div().text_color(t.ink).child(text!(t!("tile_settings.check")));
                if pill.compact {
                    check = check
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .size(px(16.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(t.surface_raised);
                }
                base = base.child(check);
            }
            let mut control = base.id(pill.id.clone()).aria_label(pill.spoken.clone());
            if quiet {
                control = control.role(Role::Note);
            } else {
                let page = cx.weak_entity();
                control = control
                    .role(Role::Button)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.pressable(0.14)))
                    .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                        let _ = page.update(cx, |stage, cx| stage.activate_setting(i, window, cx));
                    });
                if pill.swatch.is_some() || pill.icon.is_some() {
                    let label = pill.spoken.clone();
                    control = control.tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx));
                }
                if current {
                    control = control.track_focus(&self.focus);
                }
                if let Some(checked) = pill.checked {
                    control = control.aria_toggled(checked.into());
                }
            }
            elements.push(control.into_any_element());
        }
        elements
    }
}
