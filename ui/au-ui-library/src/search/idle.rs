//! The page before anything is typed: recent searches, ways to browse, and where a search looks.

use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::SourceKind;
use au_ui_kit::controls::{ButtonVariants as _, IconSized as _, Sizable as _, button, chip, empty_state, icon_button};
use au_ui_kit::{IconName, Tokens, UiCx, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Size, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, text,
};

use super::SearchView;

/// So many letters of a recent search are on its chip.
const CHIP_LETTERS: usize = 40;

const BROWSE: [(RouteKind, IconName, &str); 7] = [
    (RouteKind::Tracks, IconName::MusicNote, "find.songs-section"),
    (RouteKind::Albums, IconName::Album, "find.albums-section"),
    (RouteKind::Artists, IconName::UserRounded, "find.artists-section"),
    (RouteKind::Playlists, IconName::Playlist2, "find.playlists-section"),
    (RouteKind::Folders, IconName::Folder, "find.browse-folders"),
    (RouteKind::Mixes, IconName::MagicWand2, "find.browse-mixes"),
    (RouteKind::Bookmarks, IconName::Bookmark, "find.browse-bookmarks"),
];

impl SearchView {
    pub(super) fn idle(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let slices = self.ui.engine.slices();
        let no_library = slices.library.borrow().tracks == 0;
        let no_source = slices.sources.borrow().sources.is_empty();
        if no_library && no_source {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    empty_state(
                        IconName::Search,
                        t!("find.search-empty-title"),
                        t!("find.search-empty-help"),
                    )
                    .action(add_source(&self.ui)),
                )
                .into_any_element();
        }
        let tokens = *Tokens::get(cx);
        let mut page = v_flex().w_full().gap_6();
        if !self.recent.is_empty() {
            page = page.child(self.recent_part(&tokens, cx));
        }
        page = page.child(self.browse_part(&tokens));
        if !no_library {
            let preview = self
                .preview
                .get_or_insert_with(|| crate::recent::Preview::mount(&self.ui, cx));
            page = page.child(preview.clone());
        }
        page = page.child(self.places_part(&tokens));
        div()
            .id("search-idle")
            .size_full()
            .overflow_y_scroll()
            .child(page)
            .into_any_element()
    }

    fn recent_part(&self, tokens: &Tokens, cx: &mut Context<Self>) -> Div {
        let mut chips = h_flex().flex_wrap().gap_1p5();
        for (index, text) in self.recent.iter().enumerate() {
            let again = text.clone();
            let search = cx.listener(
                move |view: &mut SearchView, _: &ClickEvent, window: &mut Window, cx: &mut Context<SearchView>| {
                    view.search_again(again.clone(), window, cx);
                },
            );
            chips = chips.child(chip(("search-recent", index), shortened(text), false).on_click(search));
        }
        let forget = cx
            .listener(|view: &mut SearchView, _: &ClickEvent, _, cx: &mut Context<SearchView>| view.forget_recent(cx));
        let clear = icon_button(
            "search-recent-clear",
            IconName::TrashBinMinimalistic,
            t!("find.recent-clear"),
        )
        .sized(px(24.0), px(14.0))
        .on_click(forget);
        let title = h_flex()
            .gap_1()
            .child(heading("search-recent-title", t!("find.recent-title"), tokens))
            .child(clear);
        v_flex().gap_2().child(title).child(chips)
    }

    fn browse_part(&self, tokens: &Tokens) -> Div {
        let tiles = BROWSE.into_iter().enumerate().map(|(index, (kind, icon, name))| {
            let ui = self.ui.clone();
            button(("search-browse", index), t!(name))
                .h(px(44.))
                .flex_1()
                .min_w(px(114.))
                .icon(Icon::new(icon))
                .on_click(move |_, _, cx| go(&ui, kind, cx))
        });
        v_flex()
            .gap_2()
            .child(heading("search-browse-title", t!("find.browse-title"), tokens))
            .child(h_flex().flex_wrap().gap_2().children(tiles))
    }

    fn places_part(&self, tokens: &Tokens) -> Div {
        let library = (IconName::Library, t!("find.your-library"));
        let live = self
            .live
            .iter()
            .map(|section| (source_icon(section.kind), SharedString::from(section.name.clone())));
        let places = [library]
            .into_iter()
            .chain(live)
            .enumerate()
            .map(|(index, (icon, name))| {
                h_flex()
                    .gap_2()
                    .text_size(px(13.0))
                    .child(
                        Icon::new(icon)
                            .with_size(Size::Size(px(16.0)))
                            .text_color(tokens.ink_muted),
                    )
                    .min_w_0()
                    .max_w_full()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(text!(id = ("search-place", index), name)),
                    )
            });
        h_flex()
            .flex_wrap()
            .gap_2()
            .text_color(tokens.ink_muted)
            .child(heading("search-places-title", t!("find.places-title"), tokens))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_4()
                    .gap_y_2()
                    .children(places)
                    .child(add_source(&self.ui).link()),
            )
    }

    fn search_again(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(text.clone(), window, cx);
            input.focus(window, cx);
        });
        // The field does not tell about a text that was set.
        self.text_changed(text, cx);
    }
}

pub(super) fn add_source(ui: &UiCx) -> Button {
    let ui = ui.clone();
    button("search-add-source", t!("find.add-source")).on_click(move |_, _, cx| go(&ui, RouteKind::Sources, cx))
}

fn go(ui: &UiCx, kind: RouteKind, cx: &mut App) {
    let route = Route {
        kind,
        id: None,
        text: None,
    };
    ui.nav.go(route, cx);
}

fn heading(id: &'static str, title: SharedString, tokens: &Tokens) -> Div {
    div()
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink_muted)
        .child(text!(id = id, title))
}

fn source_icon(kind: SourceKind) -> IconName {
    match kind {
        SourceKind::Local => IconName::Folder,
        SourceKind::HttpPlugin => IconName::Global,
        _ => IconName::Server,
    }
}

fn shortened(text: &str) -> SharedString {
    match text.char_indices().nth(CHIP_LETTERS) {
        Some((end, _)) => format!("{}…", &text[..end]).into(),
        None => text.to_owned().into(),
    }
}
