use gpui_kit::component::input::{Input, InputContentType, InputState};
use gpui_kit::component::{Disableable, Sizable, Size};
use gpui_kit::{
    App, AppContext, ElementId, Entity, Focusable as _, IntoElement, RenderOnce, SharedString, StyleRefinement, Styled,
    Window,
};

use crate::theme::Tokens;

/// What a [`field`] holds. Keep it in the view, it has the text, the cursor and the history.
pub fn field_state(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let placeholder = placeholder.into();
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
}

/// One line to type into. `label` says what belongs there, for a screen reader.
pub fn field(state: &Entity<InputState>, label: impl Into<SharedString>) -> Field {
    Field {
        input: Input::new(state).aria_label(label),
        state: state.clone(),
        quiet: false,
    }
}

/// An input on a shade of its own. It has a line around it while someone types, and always with much contrast.
#[derive(IntoElement)]
pub struct Field {
    input: Input,
    state: Entity<InputState>,
    quiet: bool,
}

impl Field {
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.input = self.input.id(id);
        self
    }

    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.input = self.input.prefix(prefix);
        self
    }

    pub fn content_type(mut self, kind: InputContentType) -> Self {
        self.input = self.input.content_type(kind);
        self
    }

    /// With a button that shows a password.
    pub fn mask_toggle(mut self) -> Self {
        self.input = self.input.mask_toggle();
        self
    }

    /// The only field of a page, where everybody types anyway: the caret is enough to show it.
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }
}

impl Styled for Field {
    fn style(&mut self) -> &mut StyleRefinement {
        self.input.style()
    }
}

impl Sizable for Field {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.input = self.input.with_size(size);
        self
    }
}

impl Disableable for Field {
    fn disabled(mut self, disabled: bool) -> Self {
        self.input = self.input.disabled(disabled);
        self
    }
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        if tokens.lined() {
            return self.input;
        }
        let typing = !self.quiet && self.state.focus_handle(cx).is_focused(window);
        let line = if typing { tokens.focus } else { tokens.border };
        let mut input = self.input.focus_bordered(false).border_color(line);
        // A host can provide its own tint, e.g. a search field inset into a sidebar.
        if input.style().background.is_none() {
            input = input.bg(tokens.pressable(0.07));
        }
        input
    }
}
