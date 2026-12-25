//! Playlists as `.m3u8` files, which nearly every player reads and writes.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use au_contracts::engine::{EngineApi, Query, QueryResult};
use au_contracts::ids::{PlaylistId, TrackId};
use au_contracts::model::Track;
use au_contracts::provider::{SourceConfig, SourceKind};

const PAGE: u32 = 500;
/// A file may round the length of a song, or name the one of another edition.
const LENGTH_TOLERANCE_MS: u32 = 5_000;

/// One song as a file describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub artist: String,
    pub title: String,
    pub seconds: Option<u32>,
}

/// Reads what the file says about each song. Without a line for it, the name of the song's file has to do.
pub fn parse(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut described: Option<Entry> = None;
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            described = info.split_once(',').map(|(length, name)| {
                // `#EXTINF:123 key="value",Name`: some write more before the name.
                let seconds = length.split_whitespace().next().and_then(|n| n.parse::<f64>().ok());
                let seconds = seconds.filter(|n| *n > 0.0).map(|n| n.round() as u32);
                Entry { seconds, ..named(name) }
            });
        } else if !line.is_empty() && !line.starts_with('#') {
            let entry = described.take().filter(|entry| !entry.title.is_empty());
            entries.push(entry.unwrap_or_else(|| named(file_name(line))));
        }
    }
    entries
}

fn named(name: &str) -> Entry {
    let (artist, title) = name.split_once(" - ").unwrap_or(("", name));
    Entry {
        artist: artist.trim().to_owned(),
        title: title.trim().to_owned(),
        seconds: None,
    }
}

/// `03. Artist - Title.flac` in any folder becomes `Artist - Title`.
fn file_name(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = name
        .rsplit_once('.')
        .filter(|(_, end)| (1..=5).contains(&end.len()))
        .map_or(name, |(name, _)| name);
    let rest = name.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered = rest.len() < name.len() && rest.starts_with(['.', ' ', '-', '_']);
    if numbered {
        rest.trim_start_matches(['.', ' ', '-', '_'])
    } else {
        name
    }
}

/// The songs of the library that are meant, in their order, and how many entries nobody could find.
pub async fn find(engine: &dyn EngineApi, entries: &[Entry]) -> (Vec<TrackId>, usize) {
    let mut found = Vec::new();
    for entry in entries {
        let text = format!("{} {}", entry.artist, entry.title);
        let hits = match engine.query(Query::Search { text, limit: 20 }).await {
            Ok(QueryResult::Search(hits)) => hits.tracks,
            _ => Vec::new(),
        };
        found.extend(best(entry, &hits));
    }
    let missing = entries.len() - found.len();
    (found, missing)
}

fn best(entry: &Entry, hits: &[Track]) -> Option<TrackId> {
    let title = plain(&entry.title);
    let artist = plain(&entry.artist);
    let off = |track: &Track| {
        entry
            .seconds
            .map_or(0, |seconds| track.duration_ms.abs_diff(seconds.saturating_mul(1000)))
    };
    hits.iter()
        .filter(|track| plain(&track.title) == title)
        .filter(|track| {
            let theirs: BTreeSet<_> = track.artists.iter().map(|one| plain(&one.name)).collect();
            artist.is_empty()
                || theirs
                    .iter()
                    .any(|one| artist.contains(one.as_str()) || one.contains(&artist))
        })
        .filter(|track| off(track) <= LENGTH_TOLERANCE_MS)
        .min_by_key(|track| off(track))
        .map(|track| track.id)
}

/// Letters and digits only, in lower case.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The whole playlist as a file. `None` when it could not be read.
pub async fn export(engine: &dyn EngineApi, id: PlaylistId, sources: &[SourceConfig]) -> Option<String> {
    let mut tracks = Vec::new();
    loop {
        let query = Query::PlaylistItems {
            id,
            offset: tracks.len() as u32,
            limit: PAGE,
        };
        let Ok(QueryResult::Tracks(page)) = engine.query(query).await else {
            return None;
        };
        let last = page.items.is_empty();
        tracks.extend(page.items);
        if last || tracks.len() >= page.total as usize {
            return Some(write(&tracks, sources));
        }
    }
}

pub fn write(tracks: &[Track], sources: &[SourceConfig]) -> String {
    let mut out = String::from("#EXTM3U\n");
    for track in tracks {
        let artists: Vec<_> = track.artists.iter().map(|artist| artist.name.as_str()).collect();
        let name = match artists.is_empty() {
            true => track.title.clone(),
            false => format!("{} - {}", artists.join(", "), track.title),
        };
        let name = name.replace(['\r', '\n'], " ");
        let seconds = track.duration_ms.saturating_add(500) / 1000;
        // A song of a server has no path another player could open, but this app finds it again by its name.
        let place = path_of(track, sources).unwrap_or_else(|| name.clone());
        // Writing into a String cannot fail.
        let _ = writeln!(out, "#EXTINF:{seconds},{name}\n{place}");
    }
    out
}

/// Where the file of a song on this computer is: its item begins with the id of a folder of its source.
fn path_of(track: &Track, sources: &[SourceConfig]) -> Option<String> {
    track.versions.iter().find_map(|version| {
        let source = sources
            .iter()
            .find(|source| source.id == version.source && source.kind == SourceKind::Local)?;
        source.options.get("roots")?.as_array()?.iter().find_map(|root| {
            let id = root.get("id")?.as_str()?;
            let folder = root.get("path")?.as_str()?;
            let rest = version.item.strip_prefix(id)?.strip_prefix('/')?;
            let slash = if folder.contains('\\') { "\\" } else { "/" };
            let folder = folder.trim_end_matches(['/', '\\']);
            Some(format!("{folder}{slash}{}", rest.replace('/', slash)))
        })
    })
}

#[cfg(not(target_family = "wasm"))]
pub(super) use native::{import, save};

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::path::PathBuf;

    use au_contracts::engine::{Intent, Notice, NoticeLevel, PlayTarget, PlaylistIntent};
    use au_contracts::ids::PlaylistId;
    use au_ui_kit::controls::toast;
    use au_ui_kit::{UiCx, t};
    use gpui_kit::{App, PathPromptOptions, Window};

    use super::{export, find, parse};

    /// More than any playlist needs.
    const LARGEST: u64 = 8 << 20;

    fn say(ui: &UiCx, level: NoticeLevel, key: &str, args: &[(&str, String)], window: &mut Window, cx: &mut App) {
        let notice = Notice {
            level,
            key: key.to_owned(),
            args: args
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.clone()))
                .collect(),
            action: None,
        };
        toast(&notice, ui, window, cx);
    }

    /// Asks for a file and makes a playlist of what the library has from it.
    pub(in crate::playlists) fn import(ui: &UiCx, window: &mut Window, cx: &mut App) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("playlists.import")),
        });
        let ui = ui.clone();
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(paths))) = picker.await else { return };
                let Some(path) = paths.into_iter().next() else { return };
                let name = path
                    .file_stem()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let reading = cx.background_executor().spawn(async move { read(&path) });
                let entries = reading.await.map(|text| parse(&text)).unwrap_or_default();
                let (tracks, missing) = find(ui.engine.as_ref(), &entries).await;
                let _ = cx.update(|window, cx| {
                    if tracks.is_empty() {
                        return say(&ui, NoticeLevel::Warning, "playlists.import-nothing", &[], window, cx);
                    }
                    let count = tracks.len().to_string();
                    ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Create {
                        name: name.clone(),
                        what: Some(PlayTarget::Tracks(tracks)),
                        source: None,
                    }));
                    let args = [("name", name), ("found", count), ("missing", missing.to_string())];
                    let key = if missing == 0 {
                        "playlists.import-done"
                    } else {
                        "playlists.import-partly"
                    };
                    say(&ui, NoticeLevel::Success, key, &args, window, cx);
                });
            })
            .detach();
    }

    fn read(path: &PathBuf) -> Option<String> {
        if std::fs::metadata(path).ok()?.len() > LARGEST {
            return None;
        }
        // Old `.m3u` files are not UTF-8. What cannot be read there costs a letter, not the list.
        Some(String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned())
    }

    /// Asks where, and writes the playlist there.
    pub(in crate::playlists) fn save(ui: &UiCx, id: PlaylistId, name: &str, window: &mut Window, cx: &mut App) {
        let clean: String = name
            .chars()
            .map(|c| {
                if c.is_control() || "<>:\"/\\|?*".contains(c) {
                    '-'
                } else {
                    c
                }
            })
            .collect();
        let suggested = format!("{}.m3u8", clean.trim());
        let folder = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&folder, Some(&suggested));
        let ui = ui.clone();
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(path))) = picker.await else { return };
                let sources: Vec<_> = {
                    let slice = ui.engine.slices().sources.borrow().clone();
                    slice.sources.iter().map(|source| source.config.clone()).collect()
                };
                let done = match export(ui.engine.as_ref(), id, &sources).await {
                    Some(text) => {
                        let writing = cx
                            .background_executor()
                            .spawn(async move { std::fs::write(path, text) });
                        writing.await.is_ok()
                    }
                    None => false,
                };
                let _ = cx.update(|window, cx| {
                    let (level, key) = if done {
                        (NoticeLevel::Success, "playlists.export-done")
                    } else {
                        (NoticeLevel::Error, "playlists.export-failed")
                    };
                    say(&ui, level, key, &[], window, cx);
                });
            })
            .detach();
    }
}
