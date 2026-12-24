use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled,
    Window, div, px, text,
};

use crate::theme::Tokens;

/// Something that belongs together, a little above the page.
pub fn card(cx: &App) -> Div {
    let tokens = Tokens::get(cx);
    div()
        .p_4()
        .rounded(px(12.0))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border)
}

/// Where a list or a page has nothing to show: what that means, and what to do about it.
#[derive(IntoElement)]
pub struct EmptyState {
    icon: IconName,
    title: SharedString,
    help: SharedString,
    action: Option<AnyElement>,
}

pub fn empty_state(icon: IconName, title: impl Into<SharedString>, help: impl Into<SharedString>) -> EmptyState {
    EmptyState {
        icon,
        title: title.into(),
        help: help.into(),
        action: None,
    }
}

impl EmptyState {
    /// Usually a [`button`](super::button).
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        // Only `text!` is read out. Its name comes from the place in the source, so each state needs one of its own around.
        let id = self.title.clone();
        let header = EmptyHeader::new()
            .media(
                EmptyMedia::new()
                    .with_variant(EmptyMediaVariant::Icon)
                    .child(Icon::new(self.icon)),
            )
            .title(EmptyTitle::new().child(text!(self.title)))
            .description(EmptyDescription::new().child(text!(self.help)));
        div()
            .id(id)
            .size_full()
            .flex()
            .child(Empty::new().header(header).children(self.action))
    }
}

/// Holds the place of something that is still loading. Give it the size of what will come.
pub fn skeleton(width: Pixels, height: Pixels) -> Skeleton {
    Skeleton::new().w(width).h(height).rounded(px(6.0))
}
