//! Mixes and the shared tab strip for Mixes, Recent and Statistics.

mod page;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, Selectable as _, Sizable as _, button};
use au_ui_kit::{Registry, Tokens, UiCx, t};
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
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
    let mut row = h_flex()
        .id("discover-tabs")
        .test_support()
        .role(Role::Group)
        .aria_label(t!("discover.tabs-label"))
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .p(px(4.0))
        .rounded(px(10.0))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border);
    for tab in DiscoverTab::all() {
        let selected = tab == active;
        let nav = ui.nav.clone();
        let route = tab.route();
        let label = tab.label();
        let mut item = button(tab.button_id(), label.clone())
            .small()
            .ghost()
            .selected(selected)
            .aria_selected(selected)
            .accessibility_label(label)
            .on_click(move |_, _, cx| {
                nav.go(route.clone(), cx);
            });
        if selected {
            item = item
                .bg(tokens.accent_soft)
                .text_color(tokens.accent_soft_ink)
                .border_1()
                .border_color(tokens.accent);
        } else {
            item = item.text_color(tokens.ink_muted);
        }
        row = row.child(div().id(tab.id()).test_support().flex().child(item));
    }
    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .child(row)
        .into_any_element()
}

pub(crate) fn with_alpha(colour: Hsla, alpha: f32) -> Hsla {
    Hsla {
        a: (colour.a * alpha).clamp(0.0, 1.0),
        ..colour
    }
}
