//! Where the rows of a track list come from.

use au_contracts::engine::{PlayTarget, Query, TrackFilter, TrackSort};
use au_contracts::ids::PlaylistId;

/// A paged list of songs. `name` names its saved column layout.
pub trait PageSource: 'static {
    fn name(&self) -> &str;
    fn query(&self, sort: TrackSort, offset: u32, limit: u32) -> Query;
    /// The whole list as one target, when the source can name it. Without one, actions use the loaded rows.
    fn target(&self, sort: TrackSort) -> Option<PlayTarget>;
    /// Detail pages play a plain click. Library lists reserve it for selection.
    fn play_on_click(&self) -> bool {
        false
    }
    /// One album: its songs keep their own numbers.
    fn is_album(&self) -> bool {
        false
    }
    /// Whether `query` can give them in another order.
    fn can_sort(&self) -> bool {
        true
    }
}

/// `Query::Tracks` with a filter.
#[derive(Clone, Debug)]
pub struct TrackSource {
    name: String,
    filter: TrackFilter,
}

impl TrackSource {
    pub fn new(name: impl Into<String>, filter: TrackFilter) -> Self {
        Self {
            name: name.into(),
            filter,
        }
    }

    pub fn filter(&self) -> &TrackFilter {
        &self.filter
    }
}

impl PageSource for TrackSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn query(&self, sort: TrackSort, offset: u32, limit: u32) -> Query {
        Query::Tracks {
            filter: self.filter.clone(),
            sort,
            offset,
            limit,
        }
    }

    fn target(&self, sort: TrackSort) -> Option<PlayTarget> {
        Some(PlayTarget::List {
            filter: self.filter.clone(),
            sort,
        })
    }

    fn play_on_click(&self) -> bool {
        matches!(self.filter, TrackFilter::Artist(_) | TrackFilter::ArtistSearch { .. })
    }

    fn is_album(&self) -> bool {
        matches!(self.filter, TrackFilter::Album(_))
    }
}

/// `Query::PlaylistItems`.
#[derive(Clone, Debug)]
pub struct PlaylistSource {
    name: String,
    id: PlaylistId,
}

impl PlaylistSource {
    /// A playlist list whose columns are shared under the name `playlist`.
    pub fn new(id: PlaylistId) -> Self {
        Self::named("playlist", id)
    }

    pub fn named(name: impl Into<String>, id: PlaylistId) -> Self {
        Self { name: name.into(), id }
    }

    pub fn id(&self) -> PlaylistId {
        self.id
    }
}

impl PageSource for PlaylistSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn query(&self, _sort: TrackSort, offset: u32, limit: u32) -> Query {
        Query::PlaylistItems {
            id: self.id,
            offset,
            limit,
        }
    }

    fn target(&self, _sort: TrackSort) -> Option<PlayTarget> {
        Some(PlayTarget::Playlist(self.id))
    }

    /// The order of a playlist is the one its owner gave it.
    fn can_sort(&self) -> bool {
        false
    }
}
