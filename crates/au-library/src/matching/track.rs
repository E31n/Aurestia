//! Track keys, names, albums and readings.

use std::collections::BTreeSet;

use au_contracts::ids::SourceId;
use au_contracts::library::{KeyedAlbum, KeyedName, KeyedTrack, Readings};
use au_contracts::model::{MatchKey, Track};
use au_contracts::provider::RemoteTrack;

use super::features::split_feature_artists;
use super::fold::{clean_text, encode_fallback, fold_text};
use super::text::{NormalTitle, Qualifier, analyze_title};

/// Builds the keyed form of one item of a source.
pub fn key_track(source: SourceId, t: &RemoteTrack, readings: Option<&dyn Readings>) -> KeyedTrack {
    let (title, title_featured) = analyze_title(&t.title);
    let mut artists = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in &t.artists {
        for name in split_feature_artists(raw) {
            push_artist(&mut artists, &mut seen, &name);
        }
    }
    if !artists.is_empty() {
        for name in title_featured {
            push_artist(&mut artists, &mut seen, &name);
        }
    }
    let first_artist = match artists.first() {
        Some(artist) => artist.key.clone(),
        None => fallback_artist(source, t),
    };
    let key = format!("{}|{}", title_key_part(&title), first_artist);
    let sort_title = build_sort_title(&title);
    let album = keyed_album(t, &first_artist);
    let reading = match readings {
        Some(readings) => reading_for(readings, t),
        None => String::new(),
    };
    KeyedTrack {
        remote: t.clone(),
        key,
        sort_title,
        artists,
        album,
        reading,
    }
}

/// The key another device compares to find the same song.
pub fn match_key(t: &Track) -> MatchKey {
    let (title, _) = analyze_title(&t.title);
    let artist = t
        .artists
        .iter()
        .flat_map(|artist| split_feature_artists(&artist.name))
        .map(|name| artist_key(&name))
        .find(|key| !key.is_empty() && !is_stand_in_artist(key))
        .unwrap_or_default();
    let album = t.album.as_ref().and_then(|album| {
        let raw = album.title.trim();
        if raw.is_empty() {
            return None;
        }
        Some(album_title_key(raw))
    });
    let duration_s = u16::try_from(t.duration_ms / 1000).unwrap_or(u16::MAX);
    MatchKey {
        // `Track` does not carry a MusicBrainz id; the store has it beside the song.
        mbid: None,
        artist,
        title: title_key_part(&title),
        album,
        duration_s,
    }
}

fn push_artist(artists: &mut Vec<KeyedName>, seen: &mut BTreeSet<String>, raw: &str) {
    let name = raw.trim();
    if name.is_empty() {
        return;
    }
    let key = artist_key(name);
    if key.is_empty() || is_stand_in_artist(&key) {
        return;
    }
    if seen.insert(key.clone()) {
        artists.push(KeyedName {
            name: name.to_owned(),
            key,
        });
    }
}

fn artist_key(raw: &str) -> String {
    let base = clean_text(&fold_text(raw));
    match base.strip_prefix("the ") {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => base,
    }
}

fn is_stand_in_artist(key: &str) -> bool {
    matches!(
        key,
        "unknown"
            | "unknown artist"
            | "unknown artists"
            | "unknown singer"
            | "unknown performers"
            | "artist unknown"
            | "artists unknown"
            | "no artist"
            | "no name"
            | "various"
            | "various artist"
            | "various artists"
            | "va"
            | "v a"
    )
}

fn fallback_artist(source: SourceId, t: &RemoteTrack) -> String {
    format!("source:{}:{}", source.0, fallback_place(t))
}

fn fallback_place(t: &RemoteTrack) -> String {
    // MediaStore and SAF URIs use a collection or a grant as their parent,
    // not the recording's actual directory. Preserve opaque document IDs.
    if t.item.starts_with("content://") {
        return format!("document:{}", t.item);
    }
    if let Some(folder) = parent_folder(&t.item) {
        return format!("folder:{}", path_key(folder));
    }
    format!("item:{}", path_key(&t.item))
}

fn parent_folder(value: &str) -> Option<&str> {
    let index = value.rfind(['/', '\\'])?;
    let folder = value[..index].trim_end_matches(['/', '\\']);
    if folder.is_empty() { None } else { Some(folder) }
}

fn path_key(value: &str) -> String {
    let mut parts = Vec::new();
    for segment in value.split(['/', '\\']) {
        if segment.is_empty() {
            continue;
        }
        let cleaned = clean_text(&fold_text(segment));
        if cleaned.is_empty() {
            parts.push(encode_fallback(segment));
        } else {
            parts.push(cleaned);
        }
    }
    if parts.is_empty() {
        encode_fallback(value)
    } else {
        parts.join("/")
    }
}

fn title_key_part(title: &NormalTitle) -> String {
    let mut parts = Vec::with_capacity(1 + title.qualifiers.len());
    parts.push(title.base.clone());
    for qualifier in &title.qualifiers {
        parts.push(qualifier_key(qualifier));
    }
    parts.join("|")
}

fn qualifier_key(qualifier: &Qualifier) -> String {
    match qualifier {
        Qualifier::Live => "live".to_owned(),
        Qualifier::Remix(detail) => {
            let detail = clean_text(&fold_text(detail));
            if detail.is_empty() {
                "remix".to_owned()
            } else {
                format!("remix:{detail}")
            }
        }
        Qualifier::Acoustic => "acoustic".to_owned(),
        Qualifier::Instrumental => "instrumental".to_owned(),
        Qualifier::Demo => "demo".to_owned(),
        Qualifier::Edit => "edit".to_owned(),
        Qualifier::Cover => "cover".to_owned(),
        Qualifier::Karaoke => "karaoke".to_owned(),
        Qualifier::Version(text) => {
            let text = clean_text(&fold_text(text));
            format!("version:{text}")
        }
    }
}

fn build_sort_title(title: &NormalTitle) -> String {
    let base = strip_leading_article(&title.base);
    if title.qualifiers.is_empty() {
        return base.to_owned();
    }
    let mut out = base.to_owned();
    for qualifier in &title.qualifiers {
        let text = match qualifier {
            Qualifier::Live => "live".to_owned(),
            Qualifier::Remix(detail) => {
                let detail = clean_text(&fold_text(detail));
                if detail.is_empty() {
                    "remix".to_owned()
                } else {
                    format!("remix {detail}")
                }
            }
            Qualifier::Acoustic => "acoustic".to_owned(),
            Qualifier::Instrumental => "instrumental".to_owned(),
            Qualifier::Demo => "demo".to_owned(),
            Qualifier::Edit => "edit".to_owned(),
            Qualifier::Cover => "cover".to_owned(),
            Qualifier::Karaoke => "karaoke".to_owned(),
            Qualifier::Version(text) => clean_text(&fold_text(text)),
        };
        if !text.is_empty() {
            out.push(' ');
            out.push_str(&text);
        }
    }
    out
}

fn strip_leading_article(base: &str) -> &str {
    for article in ["the ", "an ", "a "] {
        if let Some(rest) = base.strip_prefix(article)
            && !rest.trim().is_empty()
        {
            return rest;
        }
    }
    base
}

fn keyed_album(t: &RemoteTrack, first_artist: &str) -> Option<KeyedAlbum> {
    let raw_title = t.album.as_deref()?.trim();
    if raw_title.is_empty() {
        return None;
    }
    let title = album_title_key(raw_title);
    let album_artist = t
        .album_artist
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .and_then(album_artist_name);
    let is_various = album_artist
        .as_ref()
        .is_some_and(|artist| artist.key == "various artists");
    let compilation = t.compilation.unwrap_or(is_various);
    let effective_artist = match &album_artist {
        Some(artist) => artist.key.clone(),
        None if compilation => "various artists".to_owned(),
        None => first_artist.to_owned(),
    };
    let key = format!("{title}|{effective_artist}");
    Some(KeyedAlbum {
        title: raw_title.to_owned(),
        key,
        artist: album_artist,
        compilation,
    })
}

fn album_title_key(raw: &str) -> String {
    let cleaned = clean_text(&fold_text(raw));
    if cleaned.is_empty() {
        encode_fallback(raw)
    } else {
        cleaned
    }
}

fn album_artist_name(raw: &str) -> Option<KeyedName> {
    let name = raw.trim();
    if name.is_empty() {
        return None;
    }
    let key = artist_key(name);
    if key.is_empty() {
        None
    } else {
        Some(KeyedName {
            name: name.to_owned(),
            key,
        })
    }
}

fn reading_for(readings: &dyn Readings, t: &RemoteTrack) -> String {
    let mut parts = Vec::new();
    let title = readings.for_search(&t.title);
    let title = title.trim();
    if !title.is_empty() {
        parts.push(title.to_owned());
    }
    for artist in &t.artists {
        let reading = readings.for_search(artist);
        let reading = reading.trim();
        if !reading.is_empty() {
            parts.push(reading.to_owned());
        }
    }
    parts.join(" ")
}
