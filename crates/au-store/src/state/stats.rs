//! Listening statistics over local days.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::engine::{DayTotal, Ranked, StatsRange, StatsReport};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, ArtistId, CoverId, TrackId, UnixMs};
use au_contracts::rt::{BoxFut, MaybeSend};

use super::{StateRepo, counts_as_play};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;
const TOP_COUNT: usize = 10;

struct RawPlay {
    track: TrackId,
    started_at: UnixMs,
    played_ms: u32,
    duration_ms: u32,
    title: String,
    cover: Option<CoverId>,
    album: Option<AlbumId>,
    album_title: Option<String>,
    album_cover: Option<CoverId>,
}

struct RawArtist {
    track: TrackId,
    artist: ArtistId,
    name: String,
    cover: Option<CoverId>,
}

struct RawStats {
    plays: Vec<RawPlay>,
    artists: Vec<RawArtist>,
}

struct TrackAgg {
    title: String,
    cover: Option<CoverId>,
    plays: u32,
    listened_ms: u64,
}

struct AlbumAgg {
    title: String,
    cover: Option<CoverId>,
    plays: u32,
    listened_ms: u64,
}

struct ArtistAgg {
    name: String,
    cover: Option<CoverId>,
    plays: u32,
    listened_ms: u64,
}

impl StateRepo {
    /// The listening statistics of a range. `now` is the caller's clock and `offset` gives the local UTC offset in
    /// minutes at a moment.
    ///
    /// Week, Month and Year cover 7, 30 and 365 local days ending with today. `by_day` lists the days that had plays,
    /// `by_hour` always has 24 numbers, and each top list has at most 10 entries. The streak counts back from today or
    /// yesterday over days with a counted play.
    pub fn stats<F>(&self, range: StatsRange, now: UnixMs, offset: F) -> BoxFut<'static, Result<StatsReport, CoreError>>
    where
        F: Fn(UnixMs) -> i32 + MaybeSend + 'static,
    {
        let db = self.db.clone();
        Box::pin(async move {
            let raw: RawStats = db
                .read(|conn| {
                    let mut plays = Vec::new();
                    {
                        let mut stmt = conn.prepare(
                            "SELECT p.track_id, p.started_at, p.played_ms, t.duration_ms, t.title, t.cover_id, \
                             t.album_id, a.title, a.cover_id \
                             FROM plays p JOIN tracks t ON t.id = p.track_id \
                             LEFT JOIN albums a ON a.id = t.album_id",
                        )?;
                        let rows = stmt.query_map([], |row| {
                            Ok(RawPlay {
                                track: TrackId(row.get(0)?),
                                started_at: row.get(1)?,
                                played_ms: row.get(2)?,
                                duration_ms: row.get(3)?,
                                title: row.get(4)?,
                                cover: row.get::<_, Option<i64>>(5)?.map(CoverId),
                                album: row.get::<_, Option<i64>>(6)?.map(AlbumId),
                                album_title: row.get(7)?,
                                album_cover: row.get::<_, Option<i64>>(8)?.map(CoverId),
                            })
                        })?;
                        for row in rows {
                            plays.push(row?);
                        }
                    }
                    let mut artists = Vec::new();
                    {
                        let mut stmt = conn.prepare(
                            "SELECT ta.track_id, ar.id, ar.name, ar.cover_id FROM track_artists ta \
                             JOIN artists ar ON ar.id = ta.artist_id \
                             WHERE ta.track_id IN (SELECT DISTINCT track_id FROM plays) \
                             ORDER BY ta.track_id, ta.position",
                        )?;
                        let rows = stmt.query_map([], |row| {
                            Ok(RawArtist {
                                track: TrackId(row.get(0)?),
                                artist: ArtistId(row.get(1)?),
                                name: row.get(2)?,
                                cover: row.get::<_, Option<i64>>(3)?.map(CoverId),
                            })
                        })?;
                        for row in rows {
                            artists.push(row?);
                        }
                    }
                    Ok(RawStats { plays, artists })
                })
                .await?;
            Ok(build_report(raw, range, now, &offset))
        })
    }
}

fn build_report<F: Fn(UnixMs) -> i32>(raw: RawStats, range: StatsRange, now: UnixMs, offset: &F) -> StatsReport {
    let today = local_day(now, offset);
    let bounds = range_days(range, today);

    let mut artist_links: BTreeMap<TrackId, Vec<usize>> = BTreeMap::new();
    for (index, link) in raw.artists.iter().enumerate() {
        let links = artist_links.entry(link.track).or_default();
        if !links.iter().any(|&other| raw.artists[other].artist == link.artist) {
            links.push(index);
        }
    }

    let mut plays = 0u32;
    let mut listened_ms = 0u64;
    let mut by_day: BTreeMap<i32, u64> = BTreeMap::new();
    let mut by_hour = [0u64; 24];
    let mut first_heard: BTreeMap<TrackId, UnixMs> = BTreeMap::new();
    let mut counted_days: BTreeSet<i64> = BTreeSet::new();
    let mut track_aggs: BTreeMap<TrackId, TrackAgg> = BTreeMap::new();
    let mut album_aggs: BTreeMap<AlbumId, AlbumAgg> = BTreeMap::new();
    let mut artist_aggs: BTreeMap<ArtistId, ArtistAgg> = BTreeMap::new();

    for play in &raw.plays {
        let local = local_ms(play.started_at, offset(play.started_at));
        let day = local.div_euclid(DAY_MS);
        let counted = counts_as_play(play.duration_ms, play.played_ms);
        if counted && day <= today {
            counted_days.insert(day);
        }
        let first = first_heard.entry(play.track).or_insert(play.started_at);
        if play.started_at < *first {
            *first = play.started_at;
        }
        if !in_bounds(day, bounds) {
            continue;
        }
        let played = u64::from(play.played_ms);
        listened_ms = listened_ms.saturating_add(played);
        if counted {
            plays = plays.saturating_add(1);
        }
        let hour = local.div_euclid(HOUR_MS).rem_euclid(24) as usize;
        by_hour[hour] = by_hour[hour].saturating_add(played);
        let day_total = by_day.entry(yyyymmdd(day)).or_default();
        *day_total = day_total.saturating_add(played);

        let track = track_aggs.entry(play.track).or_insert_with(|| TrackAgg {
            title: play.title.clone(),
            cover: play.cover,
            plays: 0,
            listened_ms: 0,
        });
        track.listened_ms = track.listened_ms.saturating_add(played);
        if counted {
            track.plays = track.plays.saturating_add(1);
        }

        if let (Some(album_id), Some(title)) = (play.album, play.album_title.as_ref()) {
            let album = album_aggs.entry(album_id).or_insert_with(|| AlbumAgg {
                title: title.clone(),
                cover: play.album_cover,
                plays: 0,
                listened_ms: 0,
            });
            album.listened_ms = album.listened_ms.saturating_add(played);
            if counted {
                album.plays = album.plays.saturating_add(1);
            }
        }

        if let Some(links) = artist_links.get(&play.track) {
            for &index in links {
                let link = &raw.artists[index];
                let artist = artist_aggs.entry(link.artist).or_insert_with(|| ArtistAgg {
                    name: link.name.clone(),
                    cover: link.cover,
                    plays: 0,
                    listened_ms: 0,
                });
                artist.listened_ms = artist.listened_ms.saturating_add(played);
                if counted {
                    artist.plays = artist.plays.saturating_add(1);
                }
            }
        }
    }

    let discovered = u32::try_from(
        first_heard
            .values()
            .filter(|&&at| in_bounds(local_day(at, offset), bounds))
            .count(),
    )
    .unwrap_or(u32::MAX);
    let streak_days = if counted_days.contains(&today) {
        count_streak(&counted_days, today)
    } else if counted_days.contains(&(today - 1)) {
        count_streak(&counted_days, today - 1)
    } else {
        0
    };

    let best_tracks = top_tracks(track_aggs);
    let best_albums = top_albums(album_aggs);
    let best_artists = top_artists(artist_aggs);
    let by_day: Vec<DayTotal> = by_day
        .into_iter()
        .map(|(day, listened_ms)| DayTotal { day, listened_ms })
        .collect();

    StatsReport {
        plays,
        listened_ms,
        streak_days,
        discovered,
        top_tracks: best_tracks,
        top_artists: best_artists,
        top_albums: best_albums,
        by_day,
        by_hour: by_hour.to_vec(),
    }
}

fn local_ms(at: UnixMs, offset_min: i32) -> i64 {
    at + i64::from(offset_min) * MINUTE_MS
}

fn local_day(at: UnixMs, offset: &impl Fn(UnixMs) -> i32) -> i64 {
    local_ms(at, offset(at)).div_euclid(DAY_MS)
}

fn range_days(range: StatsRange, today: i64) -> Option<(i64, i64)> {
    match range {
        StatsRange::Week => Some((today - 6, today)),
        StatsRange::Month => Some((today - 29, today)),
        StatsRange::Year => Some((today - 364, today)),
        _ => None,
    }
}

fn in_bounds(day: i64, bounds: Option<(i64, i64)>) -> bool {
    match bounds {
        Some((from, to)) => (from..=to).contains(&day),
        None => true,
    }
}

fn count_streak(days: &BTreeSet<i64>, from: i64) -> u32 {
    let mut day = from;
    let mut count = 0u32;
    while days.contains(&day) {
        count = count.saturating_add(1);
        day -= 1;
    }
    count
}

fn yyyymmdd(days: i64) -> i32 {
    let (year, month, day) = civil_from_days(days);
    year * 10_000 + month * 100 + day
}

pub(super) fn civil_from_days(days: i64) -> (i32, i32, i32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year as i32, month as i32, day as i32)
}

fn sort_ranked(list: &mut [Ranked]) {
    list.sort_by(|a, b| {
        b.plays
            .cmp(&a.plays)
            .then_with(|| b.listened_ms.cmp(&a.listened_ms))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn top_tracks(aggs: BTreeMap<TrackId, TrackAgg>) -> Vec<Ranked> {
    let mut list: Vec<Ranked> = aggs
        .into_iter()
        .filter(|(_, agg)| agg.plays > 0)
        .map(|(id, agg)| Ranked {
            id: id.0,
            name: agg.title,
            plays: agg.plays,
            listened_ms: agg.listened_ms,
            cover: agg.cover,
        })
        .collect();
    sort_ranked(&mut list);
    list.truncate(TOP_COUNT);
    list
}

fn top_albums(aggs: BTreeMap<AlbumId, AlbumAgg>) -> Vec<Ranked> {
    let mut list: Vec<Ranked> = aggs
        .into_iter()
        .filter(|(_, agg)| agg.plays > 0)
        .map(|(id, agg)| Ranked {
            id: id.0,
            name: agg.title,
            plays: agg.plays,
            listened_ms: agg.listened_ms,
            cover: agg.cover,
        })
        .collect();
    sort_ranked(&mut list);
    list.truncate(TOP_COUNT);
    list
}

fn top_artists(aggs: BTreeMap<ArtistId, ArtistAgg>) -> Vec<Ranked> {
    let mut list: Vec<Ranked> = aggs
        .into_iter()
        .filter(|(_, agg)| agg.plays > 0)
        .map(|(id, agg)| Ranked {
            id: id.0,
            name: agg.name,
            plays: agg.plays,
            listened_ms: agg.listened_ms,
            cover: agg.cover,
        })
        .collect();
    sort_ranked(&mut list);
    list.truncate(TOP_COUNT);
    list
}
