use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{IndexPath, Sizable as _};
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString,
    Styled as _, Subscription, TestSupportExt as _, Window, div,
};

use crate::motion::Category;
use crate::t;
use crate::theme::Tokens;

/// From here on a list has a field to search it.
const MANY: usize = 12;

/// One entry of a [`dropdown`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub value: SharedString,
    pub label: SharedString,
}

impl Entry {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

impl SearchableListItem for Entry {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }

    fn render(&self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let row = div().min_w_0().truncate().child(self.title());
        super::overlays::reveal_choice(row, Category::Dropdowns, window, cx)
    }
}

/// What a [`dropdown`] holds. Keep it in the view.
pub type DropdownState = SelectState<SearchableVec<Entry>>;

pub fn dropdown_state(entries: Vec<Entry>, chosen: &str, window: &mut Window, cx: &mut App) -> Entity<DropdownState> {
    let many = entries.len() > MANY;
    let at = entries.iter().position(|entry| entry.value == chosen);
    let at = at.map(|row| IndexPath::default().row(row));
    cx.new(|cx| SelectState::new(SearchableVec::new(entries), at, window, cx).searchable(many))
}

/// Calls `chosen` with the value of the entry a person picks.
pub fn on_choose<T: 'static>(
    state: &Entity<DropdownState>,
    cx: &mut Context<T>,
    chosen: impl Fn(&mut T, &SharedString, &mut Context<T>) + 'static,
) -> Subscription {
    cx.subscribe(state, move |view, _, event, cx| {
        let SelectEvent::Confirm(value) = event;
        if let Some(value) = value {
            chosen(view, value, cx);
        }
    })
}

/// One of many, in a list that opens on a press. `label` says what is chosen here, for a screen reader.
pub fn dropdown(
    id: impl Into<SharedString>,
    state: &Entity<DropdownState>,
    label: impl Into<SharedString>,
    width: Pixels,
    disabled: bool,
    cx: &App,
) -> impl IntoElement {
    let tokens = Tokens::get(cx);
    let mut select = Select::new(state)
        .large()
        .accessibility_label(label)
        .search_placeholder(t!("kit.dropdown-search"))
        .disabled(disabled);
    if !tokens.lined() {
        select = select.bg(tokens.pressable(0.07)).border_color(tokens.border);
    }
    div()
        .id(id.into())
        .w(width)
        .h_11()
        .max_w_full()
        .min_w_0()
        .child(select)
        .test_support()
}
