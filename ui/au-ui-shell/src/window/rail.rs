//! The rail at the left: the places of the app, then the playlists and albums somebody comes back to, then how the
//! library is doing. Closed it keeps the pictures and drops the words.

use au_contracts::engine::{Query, QueryResult, RecentKind, SourceState};
use au_contracts::ids::{AlbumId, CoverId};
use au_contracts::model::{Playlist, Track};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::backdrop::{FrostLevel, frosted};
use au_ui_kit::controls::{ButtonVariants as _, ContextMenuExt as _, Selectable as _, icon_button, navigation_button};
use au_ui_kit::cover::cover;
use au_ui_kit::playlist::Artwork;
use au_ui_kit::{IconName, Tokens, UiCx, follow, follow_when, t, type_size};
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _, Window, div, px,
    text,
};

use crate::nav;

const PLAYLISTS: usize = 12;
const ALBUMS: usize = 8;
/// Played songs are asked for, and several can come from one album.
const PLAYED: u32 = 40;

/// `panel` is how much of the window it covers, `width` how far it has opened.
pub(super) fn draw(
    ui: &UiCx,
    shelf: Entity<Shelf>,
    route: &Route,
    panel: f32,
    width: f32,
    frosted_frame: bool,
    tokens: &Tokens,
) -> impl IntoElement + use<> {
    // While it opens the words come when there is room for them.
    let icons_only = width < 150.0;
    let edge = tokens.border;
    let mut rail = div()
        .id("shell-rail")
        .test_support()
        .relative()
        .flex_shrink_0()
        .overflow_hidden()
        .w(px(panel))
        .h_full()
        .border_r_1()
        .border_color(edge);
    if frosted_frame {
        rail = rail.child(frosted(FrostLevel::Sheet));
    } else {
        rail = rail.bg(tokens.surface);
    }
    // In a short window the destinations scroll independently of the shelf.
    let places = div()
        .id("shell-places")
        .w_full()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_1();
    // Stretch the animated hitbox as well as its button. A centred wrapper
    // otherwise sizes itself to the label and moves the icons from row to row.
    let mut places = if icons_only {
        places.items_center()
    } else {
        places.items_stretch()
    };
    for index in 0..nav::RAIL.len() {
        places = places.child(place(ui, index, route, width, tokens));
    }
    let content = div()
        .flex()
        .flex_col()
        .w(px(width))
        .h_full()
        .overflow_hidden()
        .items_center()
        .gap_1()
        .px_2()
        .py_3()
        .child(places)
        .child(
            div()
                .w(px(if icons_only { 24.0 } else { width - 32.0 }))
                .h(px(1.0))
                .my_2()
                .flex_shrink_0()
                .bg(edge),
        )
        .child(div().flex_1().min_h(px(72.0)).w_full().child(shelf));
    rail.child(content)
}

fn place(ui: &UiCx, index: usize, route: &Route, width: f32, tokens: &Tokens) -> AnyElement {
    let (kind, icon) = nav::RAIL[index];
    let selected = nav::rail_place(route.kind) == kind;
    let label = nav::title(kind);
    let nav = ui.nav.clone();
    let fg = if selected {
        tokens.accent_soft_ink
    } else {
        tokens.ink_muted
    };
    let mut button = if width < 150.0 {
        icon_button(("shell-nav", index), icon, label).sized_for_rail()
    } else {
        // A label of its own would be centred, and the icons would not stand in one line.
        let content = div()
            .w_full()
            .min_w_0()
            .flex()
            .justify_start()
            .items_center()
            .gap_3()
            .px_1()
            .text_color(fg)
            .child(Icon::new(icon).with_size(px(18.0)).flex_shrink_0())
            .child(
                div()
                    .opacity(((width - 150.0) / 70.0).clamp(0.0, 1.0))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_base()
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .child(label.clone()),
            );
        Button::new(("shell-nav", index))
            .ghost()
            .accessibility_label(label)
            .child(content)
            .justify_start()
            .w_full()
            .h(px(36.0))
    };
    button = button
        .flex_shrink_0()
        .rounded(px(10.0))
        .text_color(fg)
        .selected(selected)
        .aria_selected(selected)
        .on_click(move |_, _, cx| nav.go(nav::route(kind), cx));
    navigation_button(("rail-highlight", index), button, selected, tokens).into_any_element()
}

trait ForRail {
    fn sized_for_rail(self) -> Self;
}

impl ForRail for Button {
    fn sized_for_rail(self) -> Self {
        use au_ui_kit::controls::IconSized as _;
        self.sized(px(36.0), px(18.0))
    }
}

/// One line about the sources: what is being read or what is wrong, else how many songs there are.
fn status(ui: &UiCx, tokens: &Tokens) -> Option<AnyElement> {
    let slices = ui.engine.slices();
    let sources = slices.sources.borrow().clone();
    let mut line = None;
    for source in sources.sources.iter().filter(|source| source.config.enabled) {
        let name = source.config.name.clone();
        match &source.state {
            SourceState::Failed { .. } | SourceState::Offline => {
                line = Some((t!("shell.rail-offline", source = name), true));
                break;
            }
            SourceState::NeedsLogin => {
                line = Some((t!("shell.rail-login", source = name), true));
                break;
            }
            SourceState::Syncing { .. } => line = Some((t!("shell.rail-reading", source = name), false)),
            _ => {}
        }
    }
    let songs = slices.library.borrow().tracks;
    let (words, wrong) = match line {
        Some(line) => line,
        None if songs > 0 => (t!("shell.rail-songs", count = songs), false),
        None => return None,
    };
    let nav = ui.nav.clone();
    Some(
        div()
            .id("shell-rail-status")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px(px(14.0))
            .py_1()
            .truncate()
            .cursor_pointer()
            .text_size(type_size(12.0))
            .text_color(if wrong { tokens.warning } else { tokens.ink_subtle })
            .on_click(move |_, _, cx| nav.go(nav::route(RouteKind::Sources), cx))
            .child(text!(words))
            .into_any_element(),
    )
}

/// The album a song was played from.
struct Played {
    album: AlbumId,
    title: SharedString,
    artist: SharedString,
    cover: Option<CoverId>,
}

impl Played {
    fn of(track: Track) -> Option<Self> {
        let album = track.album?;
        Some(Self {
            album: album.id,
            title: album.title.into(),
            artist: track
                .artists
                .first()
                .map(|artist| artist.name.clone())
                .unwrap_or_default()
                .into(),
            cover: track.cover,
        })
    }
}

/// The playlists changed last and the albums played last.
pub(super) struct Shelf {
    ui: UiCx,
    playlists: Vec<Playlist>,
    artwork: Artwork,
    played: Vec<Played>,
    revision: Option<u64>,
    _playback: Task<()>,
    _lists: Option<Task<()>>,
    _albums: Option<Task<()>>,
}

impl Shelf {
    pub(super) fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let slices = ui.engine.slices();
        follow(&slices.library, cx, |shelf: &mut Self, library, cx| {
            if shelf.revision.replace(library.revision) != Some(library.revision) {
                shelf.load(cx);
            }
        });
        // A position tick should neither redraw every cover nor read all playlists.
        let mut playback = slices.playback.clone();
        let mut play = playback.borrow_and_update().play;
        let watch_play = cx.spawn(async move |shelf, cx| {
            while playback.changed().await.is_ok() {
                let next = playback.borrow_and_update().play;
                if next != play {
                    play = next;
                    if shelf.update(cx, |shelf: &mut Self, cx| shelf.load_albums(cx)).is_err() {
                        break;
                    }
                }
            }
        });
        follow(&slices.sources, cx, |_: &mut Self, _, _| {});
        follow_when(
            &slices.settings,
            cx,
            |a, b| crate::settings::sidebar_details(a) != crate::settings::sidebar_details(b),
            |_: &mut Self, _, _| {},
        );
        let revision = slices.library.borrow().revision;
        let mut shelf = Self {
            ui,
            playlists: Vec::new(),
            artwork: Artwork::default(),
            played: Vec::new(),
            revision: Some(revision),
            _playback: watch_play,
            _lists: None,
            _albums: None,
        };
        shelf.load(cx);
        shelf
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let engine = self.ui.engine.clone();
        self._lists = Some(cx.spawn(async move |shelf, cx| {
            if let Ok(QueryResult::Playlists(mut lists)) = engine.query(Query::Playlists).await {
                lists.sort_by_key(|list| std::cmp::Reverse(list.updated_at));
                lists.truncate(PLAYLISTS);
                lists.shrink_to_fit();
                let artwork = Artwork::load(engine.as_ref(), lists.iter().map(|list| list.id)).await;
                let _ = shelf.update(cx, |shelf, cx| {
                    shelf.artwork = artwork;
                    shelf.playlists = lists;
                    cx.notify();
                });
            }
        }));
        self.load_albums(cx);
    }

    fn load_albums(&mut self, cx: &mut Context<Self>) {
        let engine = self.ui.engine.clone();
        self._albums = Some(cx.spawn(async move |shelf, cx| {
            let query = Query::Recent {
                what: RecentKind::Played,
                limit: PLAYED,
            };
            let Ok(QueryResult::Recent(items)) = engine.query(query).await else {
                return;
            };
            let mut played: Vec<Played> = Vec::new();
            for one in items.into_iter().filter_map(|item| Played::of(item.track?)) {
                if played.iter().all(|known| known.album != one.album) {
                    played.push(one);
                    if played.len() == ALBUMS {
                        break;
                    }
                }
            }
            let _ = shelf.update(cx, |shelf, cx| {
                shelf.played = played;
                cx.notify();
            });
        }));
    }

    fn row(
        &self,
        id: impl Into<ElementId>,
        to: Route,
        picture: Picture<'_>,
        words: (SharedString, SharedString),
        icons_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = *Tokens::get(cx);
        let selected = self.ui.nav.current(cx) == to;
        let (title, below) = words;
        let detail_id = if to.kind == RouteKind::Playlist {
            "shell-playlist-detail"
        } else {
            "shell-album-detail"
        };
        let detail_id = (detail_id, to.id.unwrap_or_default() as u64);
        let show_detail =
            !below.is_empty() && crate::settings::sidebar_details(&self.ui.engine.slices().settings.borrow());
        let side = px(if icons_only { 36.0 } else { 34.0 });
        let picture = match picture {
            Picture::Playlist(list) => self.artwork.picture(list, side),
            Picture::Cover(id) => cover(Some(id), side).round(px(7.0)).into_any_element(),
            Picture::Icon(icon) => div()
                .flex()
                .flex_shrink_0()
                .size(side)
                .items_center()
                .justify_center()
                .rounded(px(7.0))
                .bg(tokens.ink.opacity(0.07))
                .text_color(tokens.ink_muted)
                .child(Icon::new(icon).with_size(px(16.0)))
                .into_any_element(),
        };
        let nav = self.ui.nav.clone();
        let tooltip = if below.is_empty() {
            title.clone()
        } else {
            t!("shell.rail-item", title = title.to_string(), detail = below.to_string())
        };
        let mut row = Button::new(id)
            .ghost()
            .accessibility_label(tooltip.clone())
            .flex_shrink_0()
            .rounded(px(10.0))
            .selected(selected)
            .aria_selected(selected)
            .on_click(move |_, _, cx| nav.go(to.clone(), cx));
        if selected {
            row = row.bg(tokens.accent_soft_fill());
        }
        if icons_only {
            return row
                .size(px(40.0))
                .p_0()
                .tooltip(tooltip)
                .child(picture)
                .into_any_element();
        }
        row.w_full()
            .h(px(44.0))
            .min_h(type_size(40.))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(picture)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(type_size(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if selected { tokens.accent_soft_ink } else { tokens.ink })
                                    .child(title),
                            )
                            .children(show_detail.then(|| {
                                div()
                                    .id(detail_id)
                                    .test_support()
                                    .w_full()
                                    .truncate()
                                    .text_size(type_size(11.5))
                                    .text_color(tokens.ink_muted)
                                    .child(below)
                            })),
                    ),
            )
            .into_any_element()
    }
}

enum Picture<'a> {
    Playlist(&'a Playlist),
    Cover(CoverId),
    Icon(IconName),
}

impl Picture<'_> {
    fn of(cover: Option<CoverId>, icon: IconName) -> Self {
        cover.map_or(Self::Icon(icon), Self::Cover)
    }
}

impl Render for Shelf {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let icons_only = !super::frame::wide(cx) || f32::from(window.viewport_size().width) < 1100.0;
        let heading = |id: &'static str, words: SharedString| {
            (!icons_only).then(|| {
                div()
                    .w_full()
                    .px(px(8.0))
                    .flex_shrink_0()
                    .pt_3()
                    .pb_1()
                    .text_size(type_size(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_subtle)
                    .child(text!(id = id, words))
            })
        };
        let mut shelf = div()
            .id("shell-shelf")
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.0));
        if !self.playlists.is_empty() {
            shelf = shelf.children(heading("shell-shelf-playlists", t!("shell.rail-playlists")));
            for list in &self.playlists {
                let to = Route {
                    kind: RouteKind::Playlist,
                    id: Some(list.id.0),
                    text: None,
                };
                let row = self.row(
                    ("shell-playlist", list.id.0 as u64),
                    to,
                    Picture::Playlist(list),
                    (
                        list.name.clone().into(),
                        t!("shell.rail-songs", count = list.track_count),
                    ),
                    icons_only,
                    cx,
                );
                let menu = self.artwork.menu(&self.ui, list);
                let wrapper = div()
                    .id(("shell-playlist-context", list.id.0 as u64))
                    .flex_shrink_0()
                    .child(row);
                let wrapper = if icons_only { wrapper } else { wrapper.w_full() };
                shelf = shelf
                    .child(wrapper.context_menu(move |popup, window, cx| menu.apply(popup, window, cx, |menu| menu)));
            }
        }
        if !self.played.is_empty() {
            shelf = shelf.children(heading("shell-shelf-played", t!("shell.rail-played")));
            for one in &self.played {
                let to = Route {
                    kind: RouteKind::Album,
                    id: Some(one.album.0),
                    text: None,
                };
                shelf = shelf.child(self.row(
                    ("shell-album", one.album.0 as u64),
                    to,
                    Picture::of(one.cover, IconName::MusicNote),
                    (one.title.clone(), one.artist.clone()),
                    icons_only,
                    cx,
                ));
            }
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(shelf)
            .children((!icons_only).then(|| status(&self.ui, &tokens)).flatten())
    }
}
