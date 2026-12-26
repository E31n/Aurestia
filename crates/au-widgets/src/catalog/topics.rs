//! Every topic of the "App data" table as plain JSON.

use std::collections::BTreeMap;

use au_contracts::audio::OutputKind;
use au_contracts::engine::{PlayStatus, SleepMode, SourceState};
use au_contracts::lyrics::LyricLine;
use au_contracts::model::{AudioFormat, Codec};
use au_contracts::platform::Network;
use serde::Serialize;
use serde_json::{Value, json};

use super::AppData;
use super::time::{local_day, local_hour, yyyymmdd};

/// One topic by name, or `None` when it is not a topic of the app. `config` and `size` belong to a tile and are
/// filled in by the host beside the topics.
pub fn topic(name: &str, app: &dyn AppData) -> Option<Value> {
    Some(match name {
        "playing" => playing(app),
        "queue" => queue(app),
        "lyrics" => lyrics(app),
        "library" => library(app),
        "stats" => stats(app),
        "sources" => sources(app),
        "downloads" => downloads(app),
        "sound" => sound(app),
        "system" => system(app),
        "theme" => theme(app),
        _ => return None,
    })
}

fn json_name<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn playing(app: &dyn AppData) -> Value {
    let slice = app.slices().playback.borrow().clone();
    let position_ms = slice.position_at(app.mono_ms());
    let track = slice.track.as_ref();
    let title = track.map(|track| track.title.clone()).unwrap_or_default();
    let artist = track.map(join_artists).unwrap_or_default();
    let album = track
        .and_then(|track| track.album.as_ref())
        .map(|album| album.title.clone())
        .unwrap_or_default();
    let format = slice.format.or_else(|| {
        let version = slice.version?;
        let track = track?;
        track
            .versions
            .iter()
            .find(|candidate| candidate.id == version)
            .map(|candidate| candidate.format)
    });
    let source_id = slice.version.and_then(|version| {
        let track = track?;
        track
            .versions
            .iter()
            .find(|candidate| candidate.id == version)
            .map(|candidate| candidate.source)
    });
    let source = source_id
        .and_then(|id| {
            let sources = app.slices().sources.borrow();
            sources
                .sources
                .iter()
                .find(|source| source.config.id == id)
                .map(|source| source.config.name.clone())
        })
        .unwrap_or_default();
    let duration_ms = slice.duration_ms;
    let progress = if duration_ms > 0 {
        (f64::from(position_ms.min(duration_ms)) / f64::from(duration_ms)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    json!({
        "active": slice.status == PlayStatus::Playing,
        "status": json_name(&slice.status),
        "title": title,
        "artist": artist,
        "album": album,
        "cover": track.and_then(|track| track.cover).map(|cover| cover.0),
        "track": track.map(|track| track.id.0),
        "liked": track.is_some_and(|track| track.state.liked),
        "rating": track.and_then(|track| track.state.rating).unwrap_or(0),
        "position": f64::from(position_ms) / 1000.0,
        "duration": f64::from(duration_ms) / 1000.0,
        "left": f64::from(duration_ms.saturating_sub(position_ms)) / 1000.0,
        "progress": progress,
        "format": format.map(|format| format_line(&format)).unwrap_or_default(),
        "source": source,
        "speed": f64::from(slice.dsp.speed),
    })
}

fn join_artists(track: &au_contracts::model::Track) -> String {
    track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_line(format: &AudioFormat) -> String {
    let mut parts = vec![codec_name(format.codec).to_string()];
    if let Some(depth) = format.bit_depth {
        parts.push(format!("{depth} bit"));
    }
    if let Some(rate) = format.sample_rate_hz {
        if rate % 1000 == 0 {
            parts.push(format!("{} kHz", rate / 1000));
        } else {
            parts.push(format!("{:.1} kHz", f64::from(rate) / 1000.0));
        }
    }
    if let Some(kbps) = format.bitrate_kbps {
        parts.push(format!("{} kbps", grouped(kbps)));
    }
    parts.join(" / ")
}

fn codec_name(codec: Codec) -> &'static str {
    match codec {
        Codec::Flac => "FLAC",
        Codec::Alac => "ALAC",
        Codec::Wav => "WAV",
        Codec::Aiff => "AIFF",
        Codec::Mp3 => "MP3",
        Codec::Aac => "AAC",
        Codec::HeAac => "HE-AAC",
        Codec::Opus => "Opus",
        Codec::Vorbis => "Vorbis",
        _ => "Other",
    }
}

fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let first = match digits.len() % 3 {
        0 => 3,
        other => other,
    };
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && index >= first && (index - first).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

fn queue(app: &dyn AppData) -> Value {
    let slice = app.slices().queue.borrow().clone();
    let name = slice
        .queues
        .iter()
        .find(|queue| queue.id == slice.active)
        .map(|queue| queue.name.clone())
        .unwrap_or_default();
    let left = if slice.current.is_some() {
        slice
            .place
            .map_or(slice.count, |place| slice.count.saturating_sub(place.saturating_add(1)))
    } else {
        slice.count
    };
    let key = |entry: &au_contracts::engine::QueueItem| {
        // Without the revision: a card stays the same card when the queue moves on.
        format!("{}:{}:{}", slice.active.0, entry.ordinal, entry.track.0)
    };
    let next: Vec<Value> = slice
        .next
        .iter()
        .map(|entry| {
            json!({
                "id": entry.ordinal,
                "key": key(entry),
                "track": entry.track.0,
                "title": entry.title,
                "name": entry.title,
                "artist": entry.artist,
                "cover": entry.cover.map(|cover| cover.0),
                "duration": f64::from(entry.duration_ms) / 1000.0,
            })
        })
        .collect();
    let all: Vec<Value> = slice
        .queues
        .iter()
        .map(|queue| {
            json!({
                "id": queue.id.0,
                "name": queue.name,
                "icon": queue.icon,
                "count": queue.count,
                "title": queue.current_title.clone().unwrap_or_default(),
            })
        })
        .collect();
    json!({
        "name": name,
        "count": slice.count,
        "left": left,
        "leftTime": slice.after_current_ms as f64 / 1000.0,
        "shuffle": json_name(&slice.shuffle),
        "repeat": json_name(&slice.repeat),
        "currentKey": slice.current.as_ref().map(key).unwrap_or_default(),
        "next": next,
        "all": all,
    })
}

fn lyrics(app: &dyn AppData) -> Value {
    let slice = app.slices().lyrics.borrow().clone();
    let playback = app.slices().playback.borrow().clone();
    let position_ms = i64::from(playback.position_at(app.mono_ms()));
    let (line, next, translation, romanized, lines) = match slice.doc.as_deref() {
        None => (String::new(), String::new(), String::new(), String::new(), Vec::new()),
        Some(doc) => {
            let position = (position_ms + i64::from(slice.offset_ms)).max(0);
            let current = doc.lines.iter().rposition(|line| i64::from(line.start_ms) <= position);
            let current_line = current.and_then(|index| doc.lines.get(index));
            let next_line = match current {
                Some(index) => doc.lines.get(index + 1),
                None => doc.lines.first(),
            };
            let window = lyric_window(&doc.lines, current);
            (
                line_text(current_line),
                line_text(next_line),
                current_line
                    .and_then(|line| line.translation.clone())
                    .unwrap_or_default(),
                current_line.and_then(|line| line.romanized.clone()).unwrap_or_default(),
                window,
            )
        }
    };
    json!({
        "state": json_name(&slice.state),
        "line": line,
        "next": next,
        "translation": translation,
        "romanized": romanized,
        "lines": lines,
    })
}

fn lyric_window(lines: &[LyricLine], current: Option<usize>) -> Vec<Value> {
    if lines.is_empty() {
        return Vec::new();
    }
    let start = match current {
        Some(index) => {
            let mut start = index.saturating_sub(2);
            if start + 5 > lines.len() {
                start = lines.len().saturating_sub(5);
            }
            start
        }
        None => 0,
    };
    lines
        .iter()
        .enumerate()
        .skip(start)
        .take(5)
        .map(|(index, line)| {
            json!({
                "text": line.text,
                "translation": line.translation.clone().unwrap_or_default(),
                "romanized": line.romanized.clone().unwrap_or_default(),
                "start": line.start_ms,
                "end": line.end_ms,
                "active": current == Some(index),
            })
        })
        .collect()
}

fn line_text(line: Option<&LyricLine>) -> String {
    line.map(|line| line.text.clone()).unwrap_or_default()
}

fn library(app: &dyn AppData) -> Value {
    let slice = app.slices().library.borrow().clone();
    json!({
        "tracks": slice.tracks,
        "albums": slice.albums,
        "artists": slice.artists,
        "hours": slice.total_ms as f64 / 3_600_000.0,
    })
}

fn stats(app: &dyn AppData) -> Value {
    let report = app.stats();
    let now = app.unix_ms();
    let offset = app.utc_offset_min(now);
    let today = local_day(now, offset);
    let by_day: BTreeMap<i32, u64> = report.by_day.iter().map(|day| (day.day, day.listened_ms)).collect();
    let days: Vec<f64> = (0..28)
        .rev()
        .map(|back| {
            let day = today - i64::from(back);
            by_day.get(&yyyymmdd(day)).copied().unwrap_or(0) as f64 / 60_000.0
        })
        .collect();
    let today_minutes = days.last().copied().unwrap_or(0.0);
    let week_minutes: f64 = days.iter().skip(days.len().saturating_sub(7)).sum();
    let hours: Vec<f64> = (0..24)
        .map(|hour| report.by_hour.get(hour).copied().unwrap_or(0) as f64 / 60_000.0)
        .collect();
    let top_tracks: Vec<Value> = report
        .top_tracks
        .iter()
        .map(|ranked| ranked_item(ranked, "track"))
        .collect();
    let top_artists: Vec<Value> = report
        .top_artists
        .iter()
        .map(|ranked| ranked_item(ranked, "artist"))
        .collect();
    let top_albums: Vec<Value> = report
        .top_albums
        .iter()
        .map(|ranked| ranked_item(ranked, "album"))
        .collect();
    json!({
        "today": today_minutes,
        "week": week_minutes,
        "streak": report.streak_days,
        "plays": report.plays,
        "topTracks": top_tracks,
        "topArtists": top_artists,
        "topAlbums": top_albums,
        "days": days,
        "hours": hours,
    })
}

fn ranked_item(ranked: &au_contracts::engine::Ranked, kind: &str) -> Value {
    let mut value = serde_json::Map::new();
    value.insert("id".into(), json!(ranked.id));
    value.insert("title".into(), json!(ranked.name));
    value.insert("name".into(), json!(ranked.name));
    value.insert("cover".into(), json!(ranked.cover.map(|cover| cover.0)));
    value.insert("count".into(), json!(ranked.plays));
    value.insert("duration".into(), json!(ranked.listened_ms as f64 / 1000.0));
    match kind {
        "track" => {
            value.insert("track".into(), json!(ranked.id));
        }
        "artist" => {
            value.insert("artist".into(), json!(ranked.name));
        }
        _ => {
            value.insert("album".into(), json!(ranked.name));
        }
    }
    Value::Object(value)
}

fn sources(app: &dyn AppData) -> Value {
    let slice = app.slices().sources.borrow().clone();
    let mut online = 0u32;
    let mut problems = 0u32;
    let list: Vec<Value> = slice
        .sources
        .iter()
        .map(|source| {
            if source.config.enabled {
                match &source.state {
                    SourceState::Idle | SourceState::Syncing { .. } => online = online.saturating_add(1),
                    SourceState::Offline | SourceState::NeedsLogin | SourceState::Failed { .. } => {
                        problems = problems.saturating_add(1);
                    }
                    _ => {}
                }
            }
            json!({
                "id": source.config.id.0,
                "name": source.config.name,
                "kind": json_name(&source.config.kind),
                "state": source_state_name(&source.state),
                "songs": source.tracks,
            })
        })
        .collect();
    json!({
        "list": list,
        "online": online,
        "problems": problems,
    })
}

fn source_state_name(state: &SourceState) -> &'static str {
    match state {
        SourceState::Idle => "idle",
        SourceState::Syncing { .. } => "syncing",
        SourceState::Offline => "offline",
        SourceState::NeedsLogin => "needsLogin",
        SourceState::Failed { .. } => "failed",
        _ => "unknown",
    }
}

fn downloads(app: &dyn AppData) -> Value {
    let slice = app.slices().downloads.borrow().clone();
    let count = u32::try_from(slice.items.len()).unwrap_or(u32::MAX);
    let active = slice
        .items
        .iter()
        .filter(|item| item.state == au_contracts::engine::DownloadState::Running)
        .count();
    let active = u32::try_from(active).unwrap_or(u32::MAX);
    let mut done = 0u64;
    let mut total = 0u64;
    for item in &slice.items {
        if let Some(bytes) = item.bytes_total
            && bytes > 0
        {
            done = done.saturating_add(item.bytes_done.min(bytes));
            total = total.saturating_add(bytes);
        }
    }
    let progress = if total > 0 {
        (done as f64 / total as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    json!({
        "count": count,
        "active": active,
        "progress": progress,
        "used": slice.used_bytes,
    })
}

fn sound(app: &dyn AppData) -> Value {
    let playback = app.slices().playback.borrow().clone();
    let sound = app.slices().sound.borrow().clone();
    let after_current_ms = app.slices().queue.borrow().after_current_ms;
    let eq = sound
        .active_eq
        .and_then(|id| {
            sound
                .eq_profiles
                .iter()
                .find(|profile| profile.id == id)
                .map(|profile| profile.name.clone())
        })
        .unwrap_or_default();
    let output = playback
        .output
        .as_ref()
        .map_or("system", |device| output_kind_name(device.kind));
    let ambient = serde_json::to_value(&playback.ambient).unwrap_or_else(|_| Value::Array(Vec::new()));
    json!({
        "volume": f64::from(playback.dsp.volume),
        "muted": playback.dsp.muted,
        "output": output,
        "eq": eq,
        "crossfade": f64::from(playback.dsp.crossfade_ms) / 1000.0,
        "ambient": ambient,
        "sleepLeft": sleep_left(&playback, app.mono_ms(), after_current_ms),
    })
}

fn output_kind_name(kind: OutputKind) -> &'static str {
    match kind {
        OutputKind::Speakers => "speakers",
        OutputKind::Headphones => "headphones",
        OutputKind::Bluetooth => "bluetooth",
        OutputKind::Usb => "usb",
        OutputKind::Hdmi => "hdmi",
        OutputKind::Cast => "cast",
        _ => "unknown",
    }
}

fn sleep_left(playback: &au_contracts::engine::PlaybackSlice, mono_ms: u64, after_current_ms: u64) -> f64 {
    let Some(sleep) = &playback.sleep else {
        return 0.0;
    };
    match sleep.mode {
        SleepMode::Off => 0.0,
        SleepMode::After { .. } => sleep
            .ends_at_mono_ms
            .map_or(0.0, |end| end.saturating_sub(mono_ms) as f64 / 1000.0),
        SleepMode::EndOfTrack => {
            let position = playback.position_at(mono_ms);
            f64::from(playback.duration_ms.saturating_sub(position)) / 1000.0
        }
        SleepMode::EndOfQueue => {
            let position = playback.position_at(mono_ms);
            (f64::from(playback.duration_ms.saturating_sub(position)) + after_current_ms as f64) / 1000.0
        }
        _ => 0.0,
    }
}

fn system(app: &dyn AppData) -> Value {
    let slice = app.slices().system.borrow().clone();
    let now = app.unix_ms();
    let offset = app.utc_offset_min(now);
    let hour = local_hour(now, offset);
    let greeting = match hour {
        5..=11 => "Good morning",
        12..=16 => "Good afternoon",
        17..=21 => "Good evening",
        _ => "Good night",
    };
    let battery = slice.battery;
    json!({
        "time": now,
        "date": now,
        "greeting": greeting,
        "battery": battery.map(|battery| battery.percent),
        "charging": battery.is_some_and(|battery| battery.charging),
        "online": slice.network != Network::Offline,
    })
}

fn theme(app: &dyn AppData) -> Value {
    let slice = app.slices().theme.borrow().clone();
    serde_json::to_value(slice.tokens.as_ref()).unwrap_or_else(|_| json!({}))
}
