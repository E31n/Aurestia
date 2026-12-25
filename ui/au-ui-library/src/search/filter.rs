//! The chips under the field: which part of the results is shown.

use au_contracts::ids::SourceId;
use au_ui_kit::controls::chip;
use au_ui_kit::t;
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _,
};

use super::SearchView;
use super::model::hits_empty;

/// A part of the results, or all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Songs,
    Albums,
    Artists,
    Playlists,
    Lyrics,
    Source(SourceId),
}

impl Filter {
    /// Whether `part` is to be seen under this filter.
    pub(super) fn shows(self, part: Self) -> bool {
        self == Self::All || self == part
    }

    fn chip_id(self) -> ElementId {
        self.id("search-filter", "search-filter-source")
    }

    /// Of the row that opens the whole part.
    pub(super) fn show_all_id(self) -> ElementId {
        self.id("search-show-all", "search-show-all-source")
    }

    fn id(self, part: &'static str, of_source: &'static str) -> ElementId {
        let number: usize = match self {
            Self::All => 0,
            Self::Songs => 1,
            Self::Albums => 2,
            Self::Artists => 3,
            Self::Playlists => 4,
            Self::Lyrics => 5,
            Self::Source(source) => return (of_source, source.0 as u64).into(),
        };
        (part, number).into()
    }
}

struct Part {
    filter: Filter,
    name: SharedString,
    count: usize,
    loading: bool,
}

impl SearchView {
    pub(super) fn choose_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.selected = None;
        self.rebuild_rows();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn filter_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut bar = h_flex()
            .id("search-filters")
            .role(Role::Group)
            .aria_label(t!("find.filters"))
            .flex_wrap()
            .gap_1p5();
        for part in self.parts() {
            let filter = part.filter;
            let chosen = self.filter == filter;
            if part.count == 0 && !part.loading && !chosen && filter != Filter::All {
                continue;
            }
            let label = if part.count == 0 && part.loading {
                part.name
            } else {
                t!("find.filter-count", name = part.name.to_string(), count = part.count)
            };
            let choose = cx.listener(
                move |view: &mut SearchView, _: &ClickEvent, _, cx: &mut Context<SearchView>| {
                    view.choose_filter(filter, cx);
                },
            );
            bar = bar.child(chip(filter.chip_id(), label, chosen).on_click(choose));
        }
        bar.into_any_element()
    }

    fn parts(&self) -> Vec<Part> {
        let hits = self.library.hits.as_ref().map(|answer| &answer.hits);
        let [songs, albums, artists, playlists, lyrics] = hits.map_or([0; 5], |hits| {
            [
                hits.tracks.len(),
                hits.albums.len(),
                hits.artists.len(),
                hits.playlists.len(),
                hits.lyrics.len(),
            ]
        });
        // While the results of the last text are still there, their chips stay as they are.
        let loading = self.library_loading() && hits.is_none_or(hits_empty);
        let mut parts: Vec<Part> = [
            (Filter::Songs, t!("find.songs-section"), songs),
            (Filter::Albums, t!("find.albums-section"), albums),
            (Filter::Artists, t!("find.artists-section"), artists),
            (Filter::Playlists, t!("find.playlists-section"), playlists),
            (Filter::Lyrics, t!("find.lyrics-section"), lyrics),
        ]
        .into_iter()
        .map(|(filter, name, count)| Part {
            filter,
            name,
            count,
            loading,
        })
        .collect();
        parts.extend(self.live.iter().map(|section| Part {
            filter: Filter::Source(section.source),
            name: section.name.clone().into(),
            count: section.hits.as_ref().map_or(0, |answer| answer.hits.len()),
            loading: self.section_loading(section),
        }));
        let all = Part {
            filter: Filter::All,
            name: t!("find.filter-all"),
            count: parts.iter().map(|part| part.count).sum(),
            loading: parts.iter().any(|part| part.loading),
        };
        parts.insert(0, all);
        parts
    }
}
