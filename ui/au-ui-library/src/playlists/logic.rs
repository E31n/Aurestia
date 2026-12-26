//! Pure parts of playlists: drop positions and view sorting.

use au_contracts::engine::Spot;
use au_contracts::ids::TrackId;
use au_contracts::model::Track;
use au_ui_kit::t;
use gpui_kit::SharedString;

/// How many songs one page asks for. `Query::PlaylistItems` allows at most 500.
pub(super) const PAGE_SIZE: u32 = 200;

/// One song with its place in the playlist, kept when the view is sorted.
#[derive(Clone, Debug)]
pub(super) struct PItem {
    pub index: u32,
    pub track: Track,
}

/// The place of a song, without the whole track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placed {
    pub index: u32,
    pub track: TrackId,
}

/// One `Move` intent to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MoveStep {
    pub from: Spot,
    pub to: u32,
}

/// The moves that put the selected songs at `gap` in the playlist, keeping their order.
///
/// `gap` is before the row with that index in the current list; `total` is the number of rows.
/// `Move.to` is the final index after the song has been taken out, as the engine expects.
pub(super) fn plan_moves(selected: &[Placed], gap: usize, total: usize) -> Vec<MoveStep> {
    if total == 0 {
        return Vec::new();
    }
    let mut selected: Vec<Placed> = selected
        .iter()
        .copied()
        .filter(|item| (item.index as usize) < total)
        .collect();
    selected.sort_by_key(|item| item.index);
    selected.dedup_by_key(|item| item.index);
    if selected.is_empty() {
        return Vec::new();
    }
    let gap = gap.min(total);
    let before = selected.iter().filter(|item| (item.index as usize) < gap).count();
    let start = gap.saturating_sub(before);
    let mut steps = Vec::new();
    // Songs that move up go first, in their order: the ones moving down are all
    // in front of them, so their places do not change. Songs that move down
    // follow from the end, so earlier ones keep their places too.
    for (slot, item) in selected.iter().enumerate() {
        let target = start + slot;
        if target < item.index as usize {
            steps.push(MoveStep {
                from: Spot {
                    index: item.index,
                    track: item.track,
                },
                to: target as u32,
            });
        }
    }
    for (slot, item) in selected.iter().enumerate().rev() {
        let target = start + slot;
        if target > item.index as usize {
            steps.push(MoveStep {
                from: Spot {
                    index: item.index,
                    track: item.track,
                },
                to: target as u32,
            });
        }
    }
    steps
}

/// A way to sort a playlist without changing its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlaylistSort {
    Title,
    Artist,
    Album,
    Length,
}

impl PlaylistSort {
    pub(super) const ALL: [Self; 4] = [Self::Title, Self::Artist, Self::Album, Self::Length];

    pub(super) fn label(self) -> SharedString {
        match self {
            Self::Title => t!("playlists.sort-title"),
            Self::Artist => t!("playlists.sort-artist"),
            Self::Album => t!("playlists.sort-album"),
            Self::Length => t!("playlists.sort-length"),
        }
    }

    /// Stable sorting preserves the playlist order when keys match.
    pub(super) fn order(self, items: &mut [&PItem]) {
        match self {
            Self::Title => items.sort_by_cached_key(|item| lower(&item.track.title)),
            Self::Artist => items.sort_by_cached_key(|item| artists_key(&item.track)),
            Self::Album => items.sort_by_cached_key(|item| album_key(&item.track)),
            Self::Length => items.sort_by_key(|item| item.track.duration_ms),
        }
    }
}

fn lower(text: &str) -> String {
    text.to_lowercase()
}

fn artists_key(track: &Track) -> String {
    let joined = track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    lower(&joined)
}

fn album_key(track: &Track) -> String {
    track
        .album
        .as_ref()
        .map(|album| lower(&album.title))
        .unwrap_or_default()
}
