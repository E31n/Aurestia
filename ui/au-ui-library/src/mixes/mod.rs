//! Mixes and the shared tab strip for Mixes, Recent and Statistics.

mod page;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, Selectable as _, button};
use au_ui_kit::{Registry, Tokens, UiCx, t};
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, Hsla, InteractiveElement as _, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px,
};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Mixes, page::open);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiscoverTab {
    Mixes,
    Recent,
    Stats,
}

impl DiscoverTab {
    fn all() -> [Self; 3] {
        [Self::Mixes, Self::Recent, Self::Stats]
    }

    fn id(self) -> &'static str {
        match self {
            Self::Mixes => "discover-tab-mixes",
            Self::Recent => "discover-tab-recent",
            Self::Stats => "discover-tab-stats",
        }
    }

    fn button_id(self) -> &'static str {
        match self {
            Self::Mixes => "discover-tab-mixes-button",
            Self::Recent => "discover-tab-recent-button",
            Self::Stats => "discover-tab-stats-button",
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Mixes => t!("discover.tab-mixes"),
            Self::Recent => t!("discover.tab-recent"),
            Self::Stats => t!("discover.tab-stats"),
        }
    }

    fn route(self) -> Route {
        let kind = match self {
            Self::Mixes => RouteKind::Mixes,
            Self::Recent => RouteKind::Recent,
            Self::Stats => RouteKind::Stats,
        };
        Route {
            kind,
            id: None,
            text: None,
        }
    }
}

/// A calm row of navigation tabs shared by Mixes, Recent and Statistics. Routes remain separate.
pub(crate) fn discover_tabs(active: DiscoverTab, ui: &UiCx, tokens: &Tokens) -> AnyElement {
    let mut row = tab_strip("discover-tabs", t!("discover.tabs-label"), tokens);
    for tab in DiscoverTab::all() {
        let selected = tab == active;
        let nav = ui.nav.clone();
        let route = tab.route();
        let label = tab.label();
        let item =
            tab_button(tab.button_id(), label, selected, tokens).on_click(move |_, _, cx| nav.go(route.clone(), cx));
        let item = au_ui_kit::controls::navigation_button(tab.button_id(), item, selected, tokens);
        row = row.child(div().id(tab.id()).test_support().flex().child(item));
    }
    row.into_any_element()
}

pub(crate) fn tab_strip(id: &'static str, label: SharedString, tokens: &Tokens) -> impl ParentElement + IntoElement {
    h_flex()
        .id(id)
        .test_support()
        .role(Role::Group)
        .aria_label(label)
        .max_w_full()
        .flex_wrap()
        .items_center()
        .gap_1()
        .p(px(3.))
        .rounded(px(11.))
        .bg(tokens.surface)
}

pub(crate) fn tab_button(
    id: &'static str,
    label: SharedString,
    selected: bool,
    tokens: &Tokens,
) -> gpui_kit::component::button::Button {
    let item = button(id, label.clone())
        .h(px(34.))
        .ghost()
        .selected(selected)
        .aria_selected(selected)
        .accessibility_label(label);
    if selected {
        item.text_color(tokens.accent_soft_ink)
    } else {
        item.text_color(tokens.ink_muted)
    }
}

pub(crate) fn with_alpha(colour: Hsla, alpha: f32) -> Hsla {
    Hsla {
        a: (colour.a * alpha).clamp(0.0, 1.0),
        ..colour
    }
}
