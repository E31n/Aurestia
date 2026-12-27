//! Query::Artists is paged in library name order. Keep that order for ties
//! and reuse one set of summaries while the user changes the controls.

use std::cmp::Reverse;
use std::rc::Rc;

use au_contracts::engine::{EngineApi, Query, QueryResult};
use au_contracts::model::Artist;
use au_ui_kit::controls::{DropdownMenu as _, IconName, field, menu_choice, popup_menu};
use au_ui_kit::t;
use gpui_kit::component::{Side, h_flex};
use gpui_kit::{Anchor, App, IntoElement, ParentElement as _, SharedString, Styled as _, WeakEntity, px};

use super::ArtistsView;
use crate::tracks::ui::tool_button;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Name,
    Songs,
    Albums,
}

impl Sort {
    fn label(self) -> SharedString {
        match self {
            Self::Name => t!("artist.name"),
            Self::Songs => t!("artist.songs"),
            Self::Albums => t!("artist.albums"),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    WithAlbums,
    WithoutAlbums,
    MultipleSongs,
}

impl Filter {
    fn label(self) -> SharedString {
        match self {
            Self::All => t!("artist.all"),
            Self::WithAlbums => t!("artist.with-albums"),
            Self::WithoutAlbums => t!("artist.without-albums"),
            Self::MultipleSongs => t!("artist.multiple-songs"),
        }
    }

    fn matches(self, artist: &Artist) -> bool {
        match self {
            Self::All => true,
            Self::WithAlbums => artist.album_count > 0,
            Self::WithoutAlbums => artist.album_count == 0,
            Self::MultipleSongs => artist.track_count > 1,
        }
    }
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct Browse {
    sort: Sort,
    reverse: bool,
    pub filter: Filter,
    pub search: String,
}

pub(super) struct Catalog(Vec<(Rc<Artist>, String)>);

impl Catalog {
    pub async fn load(engine: &dyn EngineApi, revision: u64) -> Option<Self> {
        let mut rows = Vec::new();
        let mut total = None;
        loop {
            let offset = u32::try_from(rows.len()).ok()?;
            let QueryResult::Artists(page) = engine.query(Query::Artists { offset, limit: 500 }).await.ok()? else {
                return None;
            };
            if engine.slices().library.borrow().revision != revision
                || page.offset != offset
                || total.is_some_and(|n| n != page.total)
                || page.items.is_empty() && offset < page.total
                || page.items.len() > page.total.checked_sub(offset)? as usize
            {
                return None;
            }
            total = Some(page.total);
            rows.extend(page.items.into_iter().map(|artist| {
                let name = artist.name.to_lowercase();
                (Rc::new(artist), name)
            }));
            if rows.len() == page.total as usize {
                return Some(Self(rows));
            }
        }
    }

    pub fn matching(&self, browse: &Browse) -> Vec<Rc<Artist>> {
        let mut artists: Vec<_> = self
            .0
            .iter()
            .filter(|(artist, name)| browse.filter.matches(artist) && name.contains(&browse.search))
            .map(|(artist, _)| artist.clone())
            .collect();
        match (browse.sort, browse.reverse) {
            (Sort::Name, false) => {}
            (Sort::Name, true) => artists.reverse(),
            (Sort::Songs, false) => artists.sort_by_key(|a| Reverse(a.track_count)),
            (Sort::Songs, true) => artists.sort_by_key(|a| a.track_count),
            (Sort::Albums, false) => artists.sort_by_key(|a| Reverse(a.album_count)),
            (Sort::Albums, true) => artists.sort_by_key(|a| a.album_count),
        }
        artists
    }
}

impl ArtistsView {
    pub(super) fn tools(&self, weak: WeakEntity<Self>, cx: &App) -> impl IntoElement + use<> {
        let Browse {
            sort, reverse, filter, ..
        } = self.browse;
        let descending = (sort != Sort::Name) != reverse;
        let icon = if descending {
            IconName::SortFromTopToBottom
        } else {
            IconName::SortFromBottomToTop
        };
        let sort_view = weak.clone();
        let order = tool_button(
            "artists-sort",
            sort.label(),
            t!("artist.sort"),
            sort != Sort::Name || reverse,
            cx,
        )
        .icon(icon)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
            let mut menu = popup_menu(menu, window).check_side(Side::Right);
            for key in [Sort::Name, Sort::Songs, Sort::Albums] {
                let view = sort_view.clone();
                menu = menu.item(menu_choice(key.label()).checked(sort == key).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.browse.sort = key;
                        view.browse.reverse = false;
                        view.refresh(cx);
                    });
                }));
            }
            let view = sort_view.clone();
            menu.separator().item(
                menu_choice(t!("artist.reverse"))
                    .checked(reverse)
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.browse.reverse = !view.browse.reverse;
                            view.refresh(cx);
                        });
                    }),
            )
        });
        let filters =
            tool_button(
                "artists-filter",
                filter.label(),
                t!("artist.filter"),
                filter != Filter::All,
                cx,
            )
            .icon(IconName::Filter)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
                let mut menu = popup_menu(menu, window).check_side(Side::Right);
                for choice in [
                    Filter::All,
                    Filter::WithAlbums,
                    Filter::WithoutAlbums,
                    Filter::MultipleSongs,
                ] {
                    let view = weak.clone();
                    menu = menu.item(menu_choice(choice.label()).checked(filter == choice).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.browse.filter = choice;
                                view.refresh(cx);
                            });
                        },
                    ));
                }
                menu
            });
        h_flex()
            .max_w_full()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                field(&self.input, t!("artist.search"))
                    .id("artists-search")
                    .w(px(200.))
                    .max_w_full(),
            )
            .child(order)
            .child(filters)
    }
}
