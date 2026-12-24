//! Pages of the app. The lobby document, the command line and Android use the same names.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum RouteKind {
    Home,
    Player,
    Lyrics,
    Queue,
    Visualizer,
    Sound,
    Ambient,
    Tracks,
    Albums,
    Album,
    Artists,
    Artist,
    Playlists,
    Playlist,
    Folders,
    Search,
    Recent,
    Mixes,
    Bookmarks,
    Downloads,
    Sources,
    Stats,
    Settings,
    Customise,
    WidgetBuilder,
    Onboarding,
    Connect,
}

/// `id` names an album, artist or playlist; `text` a folder, a search, a settings page or the widget to open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub kind: RouteKind,
    pub id: Option<i64>,
    pub text: Option<String>,
}
