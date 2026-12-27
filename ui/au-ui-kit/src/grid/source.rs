//! What a cover grid shows.

use std::rc::Rc;

use au_contracts::engine::{AlbumFilter, AlbumSort, ArtistPage, Query, QueryResult};
use au_contracts::ids::CoverId;
use au_contracts::model::Artist;
use au_contracts::nav::{Route, RouteKind};
use gpui_kit::SharedString;

use crate::{UiCx, t};

/// One tile of a cover grid.
#[derive(Clone, Debug)]
pub struct GridItem {
    pub cover: Option<CoverId>,
    pub title: SharedString,
    pub second: SharedString,
    pub route: Route,
}

#[derive(Clone, Debug)]
pub struct GridPage {
    pub total: u32,
    pub items: Vec<GridItem>,
}

/// A paged list of covers. `name` names the saved tile size, under `ui.<name>`.
pub trait GridSource: 'static {
    fn name(&self) -> &str;
    /// Identifies the query parameters so a grid reloads from the top when they change.
    fn key(&self) -> String {
        self.name().to_owned()
    }
    fn query(&self, offset: u32, limit: u32) -> Query;
    fn page(&self, answer: QueryResult) -> Option<GridPage>;

    /// A locally ordered source can supply a page without querying the engine.
    fn local_page(&self, _offset: u32, _limit: u32) -> Option<QueryResult> {
        None
    }
}

impl dyn GridSource {
    // Rendering and batch selection must resolve each position in the same order.
    pub(crate) async fn load_page(&self, ui: &UiCx, offset: u32, limit: u32) -> Option<GridPage> {
        let answer = match self.local_page(offset, limit) {
            Some(page) => page,
            None => ui.engine.query(self.query(offset, limit)).await.ok()?,
        };
        self.page(answer)
    }
}

/// `Query::Albums`.
#[derive(Clone, Debug)]
pub struct AlbumSource {
    name: String,
    filter: AlbumFilter,
    sort: AlbumSort,
}

impl AlbumSource {
    pub fn new(filter: AlbumFilter) -> Self {
        Self {
            name: "albums".to_owned(),
            filter,
            sort: AlbumSort::default(),
        }
    }

    pub fn sort(mut self, sort: AlbumSort) -> Self {
        self.sort = sort;
        self
    }

    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
}

impl GridSource for AlbumSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn key(&self) -> String {
        format!("{:?}|{:?}", self.filter, self.sort)
    }

    fn query(&self, offset: u32, limit: u32) -> Query {
        Query::Albums {
            filter: self.filter.clone(),
            sort: self.sort,
            offset,
            limit,
        }
    }

    fn page(&self, answer: QueryResult) -> Option<GridPage> {
        let QueryResult::Albums(page) = answer else {
            return None;
        };
        let items = page
            .items
            .into_iter()
            .map(|album| GridItem {
                cover: album.cover,
                title: album.title.into(),
                second: album
                    .artist
                    .map(|artist| SharedString::from(artist.name))
                    .unwrap_or_else(|| t!("kit.unknown-artist")),
                route: Route {
                    kind: RouteKind::Album,
                    id: Some(album.id.0),
                    text: None,
                },
            })
            .collect();
        Some(GridPage {
            total: page.total,
            items,
        })
    }
}

/// `Query::Artists`.
#[derive(Clone, Debug)]
pub struct ArtistSource {
    name: String,
    snapshot: Option<ArtistSnapshot>,
}

#[derive(Clone, Debug)]
struct ArtistSnapshot {
    key: String,
    artists: Rc<[Rc<Artist>]>,
}

impl ArtistSource {
    pub fn new() -> Self {
        Self {
            name: "artists".to_owned(),
            snapshot: None,
        }
    }

    /// Use an ordered result for both virtualized tiles and selection. Change
    /// the key whenever the ordering, membership or library revision changes.
    pub fn indexed(key: String, artists: Vec<Rc<Artist>>) -> Self {
        Self {
            snapshot: Some(ArtistSnapshot {
                key,
                artists: artists.into(),
            }),
            ..Self::new()
        }
    }

    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
}

impl Default for ArtistSource {
    fn default() -> Self {
        Self::new()
    }
}

impl GridSource for ArtistSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn key(&self) -> String {
        self.snapshot
            .as_ref()
            .map_or_else(|| self.name.clone(), |s| s.key.clone())
    }

    fn local_page(&self, offset: u32, limit: u32) -> Option<QueryResult> {
        let artists = &self.snapshot.as_ref()?.artists;
        let items = artists
            .iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(|artist| Artist::clone(artist))
            .collect();
        Some(QueryResult::Artists(ArtistPage {
            items,
            total: artists.len() as u32,
            offset,
        }))
    }

    fn query(&self, offset: u32, limit: u32) -> Query {
        Query::Artists { offset, limit }
    }

    fn page(&self, answer: QueryResult) -> Option<GridPage> {
        let QueryResult::Artists(page) = answer else {
            return None;
        };
        let items = page
            .items
            .into_iter()
            .map(|artist| {
                let albums = t!("kit.albums", count = artist.album_count);
                let songs = t!("kit.songs", count = artist.track_count);
                GridItem {
                    cover: artist.cover,
                    title: artist.name.into(),
                    second: format!("{albums} · {songs}").into(),
                    route: Route {
                        kind: RouteKind::Artist,
                        id: Some(artist.id.0),
                        text: None,
                    },
                }
            })
            .collect();
        Some(GridPage {
            total: page.total,
            items,
        })
    }
}
