//! Helpers shared by the library tests.

use au_contracts::error::ErrorCode;
use au_contracts::ids::{SourceId, TrackId, VersionId};
use au_contracts::library::{KeyedAlbum, KeyedName, KeyedTrack};
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::RemoteTrack;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_testkit::FakeRuntime;
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params_from_iter};

#[macro_export]
macro_rules! song_args {
    ($item:expr, $title:expr, $key:expr, $ms:expr, $album:expr, $disc:expr, $no:expr, $artists:expr, $genres:expr, $mbid:expr, $codec:expr, $reading:expr, $at:expr $(,)?) => {
        $crate::harness::Args {
            item: $item,
            title: $title,
            key: $key,
            ms: $ms,
            album: $album,
            disc: $disc,
            no: $no,
            artists: $artists,
            genres: $genres,
            mbid: $mbid,
            codec: $codec,
            reading: $reading,
            at: $at,
        }
    };
}

pub struct Args<'a> {
    pub item: &'a str,
    pub title: &'a str,
    pub key: &'a str,
    pub ms: u32,
    pub album: Option<&'a str>,
    pub disc: Option<u16>,
    pub no: Option<u16>,
    pub artists: &'a [(&'a str, &'a str)],
    pub genres: &'a [&'a str],
    pub mbid: Option<&'a str>,
    pub codec: &'a str,
    pub reading: &'a str,
    pub at: i64,
}

pub fn parse_codec(name: &str) -> Codec {
    match name {
        "flac" => Codec::Flac,
        "alac" => Codec::Alac,
        "wav" => Codec::Wav,
        "aiff" => Codec::Aiff,
        "mp3" => Codec::Mp3,
        "aac" => Codec::Aac,
        "opus" => Codec::Opus,
        "vorbis" => Codec::Vorbis,
        _ => Codec::Other,
    }
}

pub fn make_format(codec: Codec) -> AudioFormat {
    match codec {
        Codec::Flac => AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: None,
        },
        Codec::Mp3 => AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(320),
        },
        Codec::Opus => AudioFormat {
            codec,
            sample_rate_hz: Some(48_000),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(160),
        },
        _ => AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: None,
        },
    }
}

pub fn keyed(args: &Args<'_>) -> KeyedTrack {
    let codec = parse_codec(args.codec);
    let artists: Vec<KeyedName> = args
        .artists
        .iter()
        .map(|(name, key)| KeyedName {
            name: (*name).to_owned(),
            key: (*key).to_owned(),
        })
        .collect();
    let album = args.album.map(|title| KeyedAlbum {
        title: title.to_owned(),
        key: title.to_owned(),
        artist: None,
        compilation: false,
    });
    KeyedTrack {
        remote: RemoteTrack {
            item: args.item.to_owned(),
            title: args.title.to_owned(),
            artists: args.artists.iter().map(|(name, _)| (*name).to_owned()).collect(),
            album: args.album.map(str::to_owned),
            album_artist: None,
            disc_no: args.disc,
            track_no: args.no,
            year: None,
            genres: args.genres.iter().map(|genre| (*genre).to_owned()).collect(),
            duration_ms: args.ms,
            format: make_format(codec),
            size_bytes: None,
            path: None,
            cover_key: None,
            mbid_recording: args.mbid.map(str::to_owned),
            mbid_album: None,
            gain: ReplayGain::default(),
            liked: None,
            rating: None,
            play_count: None,
            last_played_at: None,
            added_at: Some(args.at),
            modified_at: None,
            compilation: None,
        },
        key: args.key.to_owned(),
        sort_title: args.title.to_lowercase(),
        artists,
        album,
        reading: args.reading.to_owned(),
    }
}

pub async fn open() -> (Db, LibraryRepo) {
    let db = Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        FakeRuntime::new(),
    )
    .await
    .unwrap();
    let repo = LibraryRepo::new(db.clone());
    (db, repo)
}

pub async fn add_source(db: &Db, name: &str, kind: &str) -> SourceId {
    let name = name.to_owned();
    let kind = kind.to_owned();
    db.write("test-source", move |tx| {
        tx.execute(
            "INSERT INTO sources(kind, name, created_at) VALUES (?1, ?2, 0)",
            rusqlite::params![kind, name],
        )?;
        Ok(SourceId(tx.last_insert_rowid()))
    })
    .await
    .unwrap()
}

pub async fn track_of(db: &Db, source: SourceId, item: &str) -> TrackId {
    let item = item.to_owned();
    let id: i64 = db
        .read(move |conn| {
            conn.query_row(
                "SELECT track_id FROM track_versions WHERE source_id = ?1 AND item = ?2",
                rusqlite::params![source.0, item],
                |row| row.get::<_, i64>(0),
            )
        })
        .await
        .unwrap();
    TrackId(id)
}

pub async fn version_of(db: &Db, source: SourceId, item: &str) -> VersionId {
    let item = item.to_owned();
    let id: i64 = db
        .read(move |conn| {
            conn.query_row(
                "SELECT id FROM track_versions WHERE source_id = ?1 AND item = ?2",
                rusqlite::params![source.0, item],
                |row| row.get::<_, i64>(0),
            )
        })
        .await
        .unwrap();
    VersionId(id)
}

pub async fn upsert(db: &Db, repo: &LibraryRepo, source: SourceId, args: Args<'_>) -> TrackId {
    let item = args.item.to_owned();
    let spec = keyed(&args);
    repo.upsert(source, vec![spec]).await.unwrap();
    track_of(db, source, &item).await
}

pub async fn exec(db: &Db, sql: &'static str, params: Vec<Value>) -> usize {
    db.write("test-exec", move |tx| tx.execute(sql, params_from_iter(params.iter())))
        .await
        .unwrap()
}

pub async fn insert_id(db: &Db, sql: &'static str, params: Vec<Value>) -> i64 {
    db.write("test-insert", move |tx| {
        tx.execute(sql, params_from_iter(params.iter()))?;
        Ok(tx.last_insert_rowid())
    })
    .await
    .unwrap()
}

pub async fn scalar(db: &Db, sql: &'static str, params: Vec<Value>) -> i64 {
    db.read(move |conn| conn.query_row(sql, params_from_iter(params.iter()), |row| row.get::<_, i64>(0)))
        .await
        .unwrap()
}

pub async fn column_i64(db: &Db, sql: &'static str, params: Vec<Value>) -> Vec<i64> {
    db.read(move |conn| -> rusqlite::Result<Vec<i64>> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| row.get::<_, i64>(0))?;
        rows.collect::<rusqlite::Result<Vec<i64>>>()
    })
    .await
    .unwrap()
}

pub async fn column_string(db: &Db, sql: &'static str, params: Vec<Value>) -> Vec<String> {
    db.read(move |conn| -> rusqlite::Result<Vec<String>> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| row.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()
    })
    .await
    .unwrap()
}

pub async fn pairs_i64(db: &Db, sql: &'static str, params: Vec<Value>) -> Vec<(i64, i64)> {
    db.read(move |conn| -> rusqlite::Result<Vec<(i64, i64)>> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<(i64, i64)>>>()
    })
    .await
    .unwrap()
}

pub async fn rows_string_i64(db: &Db, sql: &'static str, params: Vec<Value>) -> Vec<(String, i64)> {
    db.read(move |conn| -> rusqlite::Result<Vec<(String, i64)>> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<(String, i64)>>>()
    })
    .await
    .unwrap()
}

pub fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let mut rest = Vec::with_capacity(items.len() - 1);
        rest.extend_from_slice(&items[..index]);
        rest.extend_from_slice(&items[index + 1..]);
        for mut tail in permutations(&rest) {
            tail.insert(0, item.clone());
            out.push(tail);
        }
    }
    out
}

pub async fn shown(db: &Db, track: TrackId) -> (String, String, i64, Option<String>, Option<String>) {
    db.read(move |conn| {
        conn.query_row(
            "SELECT title, reading, hidden, \
             (SELECT group_concat(name) FROM track_artists JOIN artists ON artists.id = artist_id WHERE track_id = tracks.id), \
             (SELECT group_concat(name) FROM track_genres JOIN genres ON genres.id = genre_id WHERE track_id = tracks.id) \
             FROM tracks WHERE id = ?1",
            [track.0],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )
    })
    .await
    .unwrap()
}

pub async fn find(db: &Db, word: &str) -> Vec<TrackId> {
    let word = word.to_owned();
    db.read(move |conn| {
        let mut stmt = conn.prepare(
            "SELECT t.id FROM tracks_fts JOIN tracks t ON t.id = tracks_fts.rowid \
             WHERE tracks_fts MATCH ?1 AND NOT t.hidden",
        )?;
        let rows = stmt.query_map([word], |row| Ok(TrackId(row.get::<_, i64>(0)?)))?;
        rows.collect::<rusqlite::Result<Vec<TrackId>>>()
    })
    .await
    .unwrap()
}

pub async fn switch(db: &Db, repo: &LibraryRepo, source: SourceId, on: bool) {
    let enabled = if on { 1 } else { 0 };
    exec(
        db,
        "UPDATE sources SET enabled = ?1 WHERE id = ?2",
        vec![Value::Integer(enabled), Value::Integer(source.0)],
    )
    .await;
    repo.switched(source).await.unwrap();
}

pub async fn missing(repo: &LibraryRepo, source: SourceId, items: &[&str], began_at: i64) {
    let owned: Vec<String> = items.iter().map(|item| (*item).to_owned()).collect();
    repo.missing(source, owned, began_at).await.unwrap();
}

pub async fn join(repo: &LibraryRepo, keep: TrackId, merge: TrackId) -> bool {
    match repo.join(keep, merge).await {
        Ok(()) => true,
        Err(error) => {
            assert_eq!(error.code, ErrorCode::Conflict);
            false
        }
    }
}

pub async fn like(db: &Db, track: TrackId) {
    exec(
        db,
        "INSERT INTO track_state(track_id, liked) VALUES (?1, 1) \
         ON CONFLICT(track_id) DO UPDATE SET liked = 1",
        vec![Value::Integer(track.0)],
    )
    .await;
}

pub async fn set_rating(db: &Db, track: TrackId, rating: Option<i64>) {
    exec(
        db,
        "INSERT INTO track_state(track_id, rating) VALUES (?1, ?2) \
         ON CONFLICT(track_id) DO UPDATE SET rating = excluded.rating",
        vec![Value::Integer(track.0), rating.map_or(Value::Null, Value::Integer)],
    )
    .await;
}

pub async fn user_lyrics(db: &Db, track: TrackId, lang: &str, body: &str) {
    exec(
        db,
        "INSERT INTO lyrics(track_id, origin, lang, format, body, fetched_at) VALUES (?1, 'user', ?2, 'plain', ?3, 0) \
         ON CONFLICT(track_id, origin, lang) DO UPDATE SET body = excluded.body",
        vec![
            Value::Integer(track.0),
            Value::Text(lang.to_owned()),
            Value::Text(body.to_owned()),
        ],
    )
    .await;
}

pub async fn download(db: &Db, version: VersionId, state: &str) {
    exec(
        db,
        "INSERT INTO downloads(version_id, state, quality, created_at) VALUES (?1, ?2, 'original', 0) \
         ON CONFLICT(version_id) DO UPDATE SET state = excluded.state",
        vec![Value::Integer(version.0), Value::Text(state.to_owned())],
    )
    .await;
}

/// What the songs.py `leave` does for one item: delete its version and tidy the song.
pub async fn leave_item(db: &Db, repo: &LibraryRepo, item: &str) {
    let item = item.to_owned();
    let probe = item.clone();
    let source: Option<i64> = db
        .read(move |conn| {
            conn.query_row(
                "SELECT source_id FROM track_versions WHERE item = ?1 ORDER BY id LIMIT 1",
                [probe],
                |row| row.get(0),
            )
            .optional()
        })
        .await
        .unwrap();
    let Some(source) = source else {
        return;
    };
    repo.missing(SourceId(source), vec![item], 1).await.unwrap();
    repo.expire(2).await.unwrap();
}
