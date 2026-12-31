use std::rc::Rc;

use gpui_kit::component::Sizable;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};

type OnChoose = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A few choices side by side, one of them is taken.
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    label: SharedString,
    choices: Vec<SharedString>,
    chosen: usize,
    on_choose: Option<OnChoose>,
}

/// `label` says what is being chosen. It is not shown, only read out.
pub fn segmented(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    choices: impl IntoIterator<Item = impl Into<SharedString>>,
    chosen: usize,
) -> Segmented {
    Segmented {
        id: id.into(),
        label: label.into(),
        choices: choices.into_iter().map(Into::into).collect(),
        chosen,
        on_choose: None,
    }
}

impl Segmented {
    pub fn on_choose(mut self, tell: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Rc::new(tell));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut bar = TabBar::new("choices").segmented().small().selected_index(self.chosen);
        if let Some(tell) = self.on_choose {
            bar = bar.on_click(move |index, window, cx| tell(*index, window, cx));
        }
        let bar = bar.children(self.choices.into_iter().map(|choice| Tab::new().label(choice)));
        // The bar takes no name of its own.
        div()
            .id(self.id)
            .key_context("AuTabs")
            .max_w_full()
            .min_w_0()
            .flex()
            .role(Role::Group)
            .aria_label(self.label)
            .child(bar)
    }
}

/// On or off, at once and without an "apply".
pub fn switch(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Switch {
    let label = label.into();
    switch_only(id, label.clone(), on).label(label)
}

/// A switch whose visible text is already part of the surrounding row.
pub fn switch_only(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Switch {
    Switch::new(id).large().accessibility_label(label).checked(on)
}
