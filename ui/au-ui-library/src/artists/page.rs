//! One artist, with an overview and paged access to the whole catalogue.

use au_contracts::engine::{
    AlbumFilter, AlbumSort, AlbumSortKey, ArtistDetail, PlayTarget, Query, QueryResult, TrackFilter,
};
use au_contracts::ids::ArtistId;
use au_contracts::nav::Route;
use au_ui_kit::controls::{ButtonVariants as _, IconName, Selectable as _, button, empty_state};
use au_ui_kit::grid::{AlbumSource, CoverGrid};
use au_ui_kit::track_list::Column;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ParentElement, Render, StatefulInteractiveElement as _, Styled, Task, Window, div, px, text,
};

use super::overview::Overview;
use crate::tracks::detail::SongTable;
use crate::tracks::ui::{Load, detail_loading};
use au_ui_kit::controls::{field, field_state};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{Entity, Subscription};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Overview,
    Songs,
    Albums,
    Bio,
}

impl Section {
    fn available(self, detail: &ArtistDetail) -> bool {
        match self {
            Self::Overview | Self::Bio => true,
            Self::Songs => detail.artist.track_count > 0 || !detail.top.is_empty(),
            Self::Albums => !detail.albums.is_empty() || !detail.appears_on.is_empty(),
        }
    }
}

pub(super) fn open(route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let id = route.id.map(ArtistId);
    cx.new(|cx| ArtistView::new(ui, id, window, cx)).into()
}

struct ArtistView {
    ui: UiCx,
    id: Option<ArtistId>,
    state: Load<ArtistDetail>,
    revision: u64,
    width: f32,
    section: Section,
    overview: Overview,
    bio: Option<Load<String>>,
    bio_task: Option<Task<()>>,
    top: Entity<SongTable>,
    filter: Entity<InputState>,
    search: String,
    _events: Subscription,
    _task: Option<Task<()>>,
}

impl ArtistView {
    fn new(ui: UiCx, id: Option<ArtistId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let state = if id.is_some() { Load::Loading } else { Load::Missing };
        let filter = field_state(t!("library.filter-songs"), window, cx);
        let events = cx.subscribe(&filter, |view: &mut Self, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                view.search = input.read(cx).value().trim().to_lowercase();
                cx.notify();
            }
        });
        let mut view = Self {
            filter,
            search: String::new(),
            _events: events,
            top: SongTable::new(ui.clone(), window, cx),
            ui,
            id,
            state,
            revision,
            width: 0.,
            section: Section::Overview,
            overview: Overview::default(),
            bio: None,
            bio_task: None,
            _task: None,
        };
        let slice = view.ui.engine.slices().library.clone();
        follow(&slice, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                view.load(cx);
            }
        });
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id else {
            return;
        };
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Artist { id }).await;
            let loaded = match answer {
                Ok(QueryResult::Artist(detail)) => Load::Ready(detail),
                Err(error) if error.code == au_contracts::error::ErrorCode::NotFound => Load::Missing,
                _ => Load::Failed,
            };
            let _ = view.update(cx, move |view, cx| {
                if view.id == Some(id) {
                    if let Load::Ready(detail) = &loaded {
                        view.top.update(cx, |top, cx| {
                            top.set(PlayTarget::Artist(id), vec![detail.top.clone()], cx)
                        });
                    }
                    view.state = loaded;
                    cx.notify();
                }
            });
        });
        self._task = Some(task);
    }

    fn load_bio(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id else { return };
        if matches!(self.bio, Some(Load::Loading | Load::Ready(_))) {
            return;
        }
        self.bio = Some(Load::Loading);
        let engine = self.ui.engine.clone();
        self.bio_task = Some(cx.spawn(async move |view, cx| {
            let result = match engine.query(Query::ArtistBio { id }).await {
                Ok(QueryResult::ArtistBio(Some(bio))) if !bio.trim().is_empty() => Load::Ready(bio),
                Ok(_) => Load::Missing,
                Err(_) => Load::Failed,
            };
            let _ = view.update(cx, |view, cx| {
                if view.id == Some(id) {
                    view.bio = Some(result);
                    cx.notify();
                }
            });
        }));
    }

    fn sections(&self, detail: &ArtistDetail, tokens: &Tokens, cx: &Context<Self>) -> AnyElement {
        let mut row = h_flex()
            .max_w_full()
            .flex_wrap()
            .gap_1()
            .p(px(2.))
            .rounded(px(10.))
            .bg(tokens.surface);
        for (section, id, label) in [
            (Section::Overview, "artist-overview", t!("library.artist-overview")),
            (Section::Songs, "artist-all-songs", t!("library.songs-filter-all")),
            (Section::Albums, "artist-all-albums", t!("library.albums-filter-all")),
            (Section::Bio, "artist-bio", t!("library.artist-bio")),
        ] {
            if !section.available(detail) {
                continue;
            }
            let selected = self.section == section;
            let item = button(id, label.clone())
                .ghost()
                .h(px(36.))
                .px(px(10.))
                .selected(selected)
                .aria_selected(selected)
                .accessibility_label(label)
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    if section == Section::Bio {
                        view.load_bio(cx);
                    }
                    view.section = section;
                    cx.notify();
                }));
            row = row.child(if selected {
                item.bg(tokens.accent_soft_fill()).text_color(tokens.accent_soft_ink)
            } else {
                item.text_color(tokens.ink_muted)
            });
        }
        div().flex().flex_shrink_0().w_full().child(row).into_any_element()
    }

    fn content(&self, detail: &ArtistDetail, narrow: bool, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let artist = &detail.artist;
        let albums = t!("kit.albums", count = artist.album_count);
        let songs = t!("kit.songs", count = artist.track_count);
        let header = crate::detail::header(
            &self.ui,
            PlayTarget::Artist(artist.id),
            artist.cover,
            artist.name.clone().into(),
            None,
            format!("{albums} · {songs}").into(),
            narrow,
        );
        let banner = div()
            .w_full()
            .flex_shrink_0()
            .rounded(px(16.))
            .bg(tokens.surface)
            .p(px(if narrow { 10. } else { 18. }))
            .child(header);
        let mut page = v_flex().size_full().gap_4().child(banner);
        if !Section::Songs.available(detail) && !Section::Albums.available(detail) {
            return page
                .child(div().flex_1().min_h_0().w_full().child(empty_state(
                    IconName::MusicNote,
                    t!("kit.no-tracks-title"),
                    t!("kit.no-tracks-help"),
                )))
                .into_any_element();
        }
        page = page.child(self.sections(detail, tokens, cx));
        // A docked sidebar can leave much less room than the window width suggests.
        let compact = narrow || (self.width > 0. && self.width < 680.);
        let panel = match self.section {
            Section::Overview => {
                self.overview
                    .render(&self.ui, detail, tokens, compact, self.top.clone().into_any_element())
            }
            Section::Bio => match self.bio.as_ref() {
                Some(Load::Ready(bio)) => div()
                    .id("artist-biography")
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .max_w(px(760.))
                            .text_color(tokens.ink)
                            .line_height(px(24.))
                            .child(text!(bio.clone())),
                    )
                    .into_any_element(),
                Some(Load::Missing) => div()
                    .text_color(tokens.ink_muted)
                    .child(text!(t!("library.artist-no-bio")))
                    .into_any_element(),
                Some(Load::Failed) => crate::page::retry("artist-bio-retry", cx, |view, cx| view.load_bio(cx)),
                _ => detail_loading(),
            },
            Section::Songs => {
                let filter = if self.search.is_empty() {
                    TrackFilter::Artist(artist.id)
                } else {
                    TrackFilter::ArtistSearch {
                        artist: artist.id,
                        text: self.search.clone(),
                    }
                };
                let list = crate::tracks::song_list(
                    &self.ui,
                    format!("artist-songs-{}-{}", artist.id.0, self.search),
                    filter,
                    "artist-songs",
                    compact,
                )
                .selection_column()
                .hidden_by_default([Column::Rating, Column::Plays, Column::Added]);
                v_flex()
                    .size_full()
                    .gap_2()
                    .child(field(&self.filter, t!("library.filter-songs")).id("artist-song-filter"))
                    .child(div().flex_1().min_h_0().w_full().child(list))
                    .into_any_element()
            }
            Section::Albums => {
                // The artist filter includes both primary releases and guest credits.
                let source = AlbumSource::new(AlbumFilter::Artist(artist.id))
                    .named("artist-albums")
                    .sort(AlbumSort {
                        by: AlbumSortKey::Year,
                        descending: false,
                    });
                let grid = CoverGrid::new(source, &self.ui);
                let grid = if compact { grid.tile_width(px(148.)) } else { grid };
                grid.into_any_element()
            }
        };
        page.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(crate::page::measure_width(self.width, cx, |view, width| {
                    view.width = width
                }))
                .child(panel),
        )
        .into_any_element()
    }
}

impl Render for ArtistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let body = match &self.state {
            Load::Loading => detail_loading(),
            Load::Failed => crate::page::retry("artist-retry", cx, |view, cx| {
                view.state = Load::Loading;
                view.load(cx);
            }),
            Load::Missing => div()
                .size_full()
                .child(empty_state(
                    IconName::UserSpeakRounded,
                    t!("library.artist-not-found-title"),
                    t!("library.artist-not-found-help"),
                ))
                .into_any_element(),
            Load::Ready(detail) => {
                if !self.section.available(detail) {
                    self.section = Section::Overview;
                }
                if self.section == Section::Overview {
                    self.overview.ensure(detail, cx);
                }
                self.content(detail, crate::page::narrow(window), &tokens, cx)
            }
        };
        crate::page::page(window, &tokens).child(body)
    }
}
