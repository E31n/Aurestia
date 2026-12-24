use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{App, AppContext, Entity, SharedString, Window};

/// What a [`field`] holds. Keep it in the view, it has the text, the cursor and the history.
pub fn field_state(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let placeholder = placeholder.into();
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
}

/// One line to type into. `label` says what belongs there, for a screen reader.
pub fn field(state: &Entity<InputState>, label: impl Into<SharedString>) -> Input {
    Input::new(state).aria_label(label)
}
