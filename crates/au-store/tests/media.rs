//! Media repositories: caches, lyrics, art and downloads.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::engine::{DownloadState, Quality};
use au_contracts::ids::{SourceId, TrackId, VersionId};
use au_contracts::lyrics::{LyricsFormat, LyricsOrigin};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::media::{
    ArtCacheEntry, DownloadRecord, LYRICS_MISS_TTL_MS, MediaRepo, StoredLyrics, TrackAnalysis, WordLine,
};
use au_testkit::FakeRuntime;
use rusqlite::params;

struct Seeded {
    source: SourceId,
    track: TrackId,
    version: VersionId,
}

async fn open() -> Db {
    Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        FakeRuntime::new(),
    )
    .await
    .unwrap()
}

async fn seed(db: &Db) -> Seeded {
    db.write::<Seeded>("seed media", |tx| {
        tx.execute(
            "INSERT INTO sources(kind, name, created_at) VALUES ('subsonic', 'Server', 0)",
            [],
        )?;
        let source = SourceId(tx.last_insert_rowid());
        tx.execute(
            "INSERT INTO tracks(title, sort_title, duration_ms, match_key, added_at) \
             VALUES ('Song', 'Song', 180_000, 'song-key', 0)",
            [],
        )?;
        let track = TrackId(tx.last_insert_rowid());
        tx.execute(
            "INSERT INTO track_versions(track_id, source_id, item, title, duration_ms, meta_json, codec, joined) \
             VALUES (?1, ?2, 'item-1', 'Song', 180_000, '{}', 'flac', 1)",
            params![track.0, source.0],
        )?;
        let version = VersionId(tx.last_insert_rowid());
        Ok(Seeded { source, track, version })
    })
    .await
    .unwrap()
}

fn lines(lines: &[(Option<u32>, &str)]) -> Vec<WordLine> {
    let line = |&(start_ms, text): &(Option<u32>, &str)| WordLine {
        start_ms,
        text: text.to_owned(),
    };
    lines.iter().map(line).collect()
}

async fn fts_tracks(db: &Db, term: &str) -> Vec<TrackId> {
    let term = term.to_owned();
    db.read(move |conn| {
        let mut stmt = conn.prepare("SELECT rowid FROM lyrics_fts WHERE lyrics_fts MATCH ?1 ORDER BY rowid")?;
        let rows = stmt.query_map([term.as_str()], |row| row.get::<_, i64>(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(TrackId(id?));
        }
        Ok(ids)
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn lru_eviction() {
    let db = open().await;
    let seeded = seed(&db).await;
    let repo = MediaRepo::new(db.clone());

    // A finished download pins the cache entry that holds the same file.
    repo.save_download(DownloadRecord {
        version: seeded.version,
        state: DownloadState::Done,
        quality: Quality::Original,
        path: Some("cache/pinned.flac".to_owned()),
        bytes_done: 300,
        bytes_total: Some(300),
        error: None,
        created_at: 1,
    })
    .await
    .unwrap();
    repo.cache_touch("streams", "a", "cache/a", 400, 10).await.unwrap();
    repo.cache_touch("streams", "b", "cache/pinned.flac", 300, 20)
        .await
        .unwrap();
    repo.cache_touch("streams", "c", "cache/c", 400, 30).await.unwrap();
    repo.cache_touch("streams", "d", "cache/d", 200, 40).await.unwrap();
    repo.cache_touch("covers", "x", "cache/x", 999, 1).await.unwrap();

    let evicted = repo.cache_evict("streams", 800).await.unwrap();
    let keys: Vec<&str> = evicted.iter().map(|entry| entry.key.as_str()).collect();
    assert_eq!(keys, vec!["a", "c"], "the oldest unpinned entries go first");
    let left: Vec<String> = repo
        .cache_entries("streams")
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert_eq!(
        left,
        vec!["b".to_owned(), "d".to_owned()],
        "the pinned entry and the newest stay"
    );
    assert_eq!(
        repo.cache_entries("covers").await.unwrap().len(),
        1,
        "other kinds are untouched"
    );

    let evicted = repo.cache_evict("streams", 0).await.unwrap();
    assert_eq!(
        evicted.iter().map(|entry| entry.key.as_str()).collect::<Vec<_>>(),
        vec!["d"]
    );
    let left: Vec<String> = repo
        .cache_entries("streams")
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert_eq!(left, vec!["b".to_owned()], "a pinned entry is never evicted");

    // The art cache never evicts art a saved preset uses.
    let art = |url: &str, bytes: u64, last_used_at: i64| ArtCacheEntry {
        url: url.to_owned(),
        image_url: None,
        page_url: None,
        path: format!("art/{last_used_at}.webp"),
        etag: None,
        width: 256,
        height: 256,
        bytes,
        fetched_at: 1,
        last_used_at,
    };
    repo.save_art(art("https://art.test/kept", 500, 10)).await.unwrap();
    repo.save_art(art("https://art.test/old", 400, 20)).await.unwrap();
    repo.save_art(art("https://art.test/new", 400, 30)).await.unwrap();
    let doc = r#"{"scene":{"art":{"kind":"link","url":"https://art.test/kept","fallback":"builtin"}}}"#;
    db.write::<()>("pin art", move |tx| {
        tx.execute(
            "INSERT INTO home_presets(name, doc_json, updated_at) VALUES ('Pinned', ?1, 0)",
            [doc],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    let evicted = repo.art_evict(900).await.unwrap();
    assert_eq!(
        evicted.iter().map(|entry| entry.url.as_str()).collect::<Vec<_>>(),
        vec!["https://art.test/old"]
    );
    assert!(repo.art("https://art.test/kept").await.unwrap().is_some());
    assert!(repo.art("https://art.test/old").await.unwrap().is_none());
    let evicted = repo.art_evict(0).await.unwrap();
    assert_eq!(
        evicted.iter().map(|entry| entry.url.as_str()).collect::<Vec<_>>(),
        vec!["https://art.test/new"]
    );
    assert!(
        repo.art("https://art.test/kept").await.unwrap().is_some(),
        "a preset's art is never evicted"
    );
}

#[tokio::test]
async fn not_found_lyrics_expire() {
    let db = open().await;
    let seeded = seed(&db).await;
    let repo = MediaRepo::new(db.clone());
    let origin = LyricsOrigin::Lrclib;
    let start = 5_000_000;

    assert!(!repo.lyrics_not_found(seeded.track, &origin, start).await.unwrap());

    repo.mark_lyrics_not_found(seeded.track, &origin, start).await.unwrap();
    assert!(repo.lyrics_not_found(seeded.track, &origin, start).await.unwrap());
    assert!(
        repo.lyrics_not_found(seeded.track, &origin, start + LYRICS_MISS_TTL_MS - 1)
            .await
            .unwrap()
    );
    assert!(
        !repo
            .lyrics_not_found(seeded.track, &origin, start + LYRICS_MISS_TTL_MS)
            .await
            .unwrap(),
        "the lookup may be tried again after 14 days"
    );

    // A miss that sat for 14 days expires; one that did not stays.
    repo.mark_lyrics_not_found(seeded.track, &origin, start).await.unwrap();
    repo.mark_lyrics_not_found(seeded.track, &LyricsOrigin::User, start)
        .await
        .unwrap();
    assert_eq!(
        repo.expire_lyrics_not_found(start + LYRICS_MISS_TTL_MS - 1)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        repo.expire_lyrics_not_found(start + LYRICS_MISS_TTL_MS).await.unwrap(),
        2
    );
    assert!(
        !repo
            .lyrics_not_found(seeded.track, &origin, start + LYRICS_MISS_TTL_MS)
            .await
            .unwrap()
    );
    assert!(
        !repo
            .lyrics_not_found(seeded.track, &LyricsOrigin::User, start + LYRICS_MISS_TTL_MS)
            .await
            .unwrap()
    );

    // Finding lyrics clears the miss for that origin.
    repo.mark_lyrics_not_found(seeded.track, &origin, start).await.unwrap();
    assert!(repo.lyrics_not_found(seeded.track, &origin, start + 1).await.unwrap());
    repo.save_lyrics(StoredLyrics {
        track: seeded.track,
        origin: origin.clone(),
        lang: Some("en".to_owned()),
        format: LyricsFormat::Plain,
        body: "made up words".to_owned(),
        lines: lines(&[(None, "made up words")]),
        chosen: true,
        offset_ms: 0,
        fetched_at: start + 2,
    })
    .await
    .unwrap();
    assert!(!repo.lyrics_not_found(seeded.track, &origin, start + 2).await.unwrap());
    assert_eq!(repo.lyrics(seeded.track).await.unwrap().len(), 1);
}

#[tokio::test]
async fn version_timing_survives_refetch_without_entering_the_lyrics_list() {
    let db = open().await;
    let track = seed(&db).await.track;
    let repo = MediaRepo::new(db.clone());
    let origin = LyricsOrigin::Sidecar;
    let mut row = StoredLyrics {
        track,
        origin: origin.clone(),
        lang: None,
        format: LyricsFormat::Lrc,
        body: "[00:01]first".into(),
        lines: lines(&[(Some(1_000), "first")]),
        chosen: true,
        offset_ms: 120,
        fetched_at: 1,
    };
    repo.save_lyrics(row.clone()).await.unwrap();
    let timing = |key: &str| repo.lyrics_timing(track, key.into(), &origin, None);
    assert_eq!(timing("first").await.unwrap(), (120, 0));
    repo.save_lyrics_timing(track, "first".into(), 0, 0, 2).await.unwrap();
    assert_eq!(timing("first").await.unwrap(), (0, 0));
    repo.save_lyrics_timing(track, "first".into(), -300, 10, 3)
        .await
        .unwrap();
    row.body = "[00:02]second".into();
    row.offset_ms = 0;
    row.lines = lines(&[(Some(2_000), "second")]);
    repo.save_lyrics(row).await.unwrap();
    assert_eq!(timing("second").await.unwrap(), (0, 0));
    assert_eq!(repo.lyrics(track).await.unwrap().len(), 1);
    repo.clear_lyrics(track).await.unwrap();
    assert!(repo.lyrics(track).await.unwrap().is_empty());
    assert_eq!(timing("first").await.unwrap(), (-300, 10));
}

#[tokio::test]
async fn chosen_lyrics_are_searchable() {
    let db = open().await;
    let seeded = seed(&db).await;
    let repo = MediaRepo::new(db.clone());
    let track = seeded.track;

    let lrc_body = "[00:01.00]lanterns in the harbor\n[00:12.50]made up closing line";
    repo.save_lyrics(StoredLyrics {
        track,
        origin: LyricsOrigin::Lrclib,
        lang: Some("en".to_owned()),
        format: LyricsFormat::Lrc,
        body: lrc_body.to_owned(),
        lines: lines(&[
            (Some(1_000), "lanterns in the harbor"),
            (Some(12_500), "made up closing line"),
        ]),
        chosen: true,
        offset_ms: 0,
        fetched_at: 10,
    })
    .await
    .unwrap();
    assert_eq!(fts_tracks(&db, "lanterns").await, vec![track]);
    assert_eq!(fts_tracks(&db, "harbor").await, vec![track]);
    assert!(fts_tracks(&db, "00").await.is_empty(), "time stamps are not indexed");
    let stored = repo.lyrics(track).await.unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].origin, LyricsOrigin::Lrclib);
    assert_eq!(stored[0].format, LyricsFormat::Lrc);
    assert_eq!(stored[0].lang.as_deref(), Some("en"));
    assert_eq!(stored[0].lines[1].start_ms, Some(12_500));
    assert!(stored[0].chosen);
    assert_eq!(
        repo.chosen_lyrics(track).await.unwrap().map(|row| row.body),
        Some(lrc_body.to_owned())
    );

    let server_origin = LyricsOrigin::Server { source: seeded.source };
    repo.save_lyrics(StoredLyrics {
        track,
        origin: server_origin.clone(),
        lang: Some("en".to_owned()),
        format: LyricsFormat::Ttml,
        body: r#"<tt><body><p begin="00:05.000"><span>replacement</span> <span>wonderful</span> words</p></body></tt>"#
            .to_owned(),
        lines: lines(&[(Some(5_000), "replacement wonderful words")]),
        chosen: false,
        offset_ms: 0,
        fetched_at: 20,
    })
    .await
    .unwrap();
    assert_eq!(
        fts_tracks(&db, "lanterns").await,
        vec![track],
        "an unchosen row does not change the index"
    );
    assert!(fts_tracks(&db, "replacement").await.is_empty());

    repo.choose_lyrics(track, &server_origin, Some("en")).await.unwrap();
    assert!(fts_tracks(&db, "lanterns").await.is_empty());
    assert_eq!(fts_tracks(&db, "replacement").await, vec![track]);
    assert_eq!(fts_tracks(&db, "wonderful").await, vec![track]);
    assert!(
        fts_tracks(&db, "begin").await.is_empty(),
        "markup and attributes are not indexed"
    );

    // Replacing the chosen row replaces the indexed text in the same transaction.
    repo.save_lyrics(StoredLyrics {
        track,
        origin: server_origin.clone(),
        lang: Some("en".to_owned()),
        format: LyricsFormat::Plain,
        body: "final verse here".to_owned(),
        lines: lines(&[(None, "final verse\nhere")]),
        chosen: false,
        offset_ms: 0,
        fetched_at: 30,
    })
    .await
    .unwrap();
    assert!(fts_tracks(&db, "replacement").await.is_empty());
    assert_eq!(fts_tracks(&db, "final").await, vec![track]);
    let chosen = repo.chosen_lyrics(track).await.unwrap().unwrap();
    assert_eq!(
        chosen.lines,
        lines(&[(None, "final verse here")]),
        "a line stays one line"
    );
    assert!(repo.chosen_lyrics(track).await.unwrap().is_some_and(|row| row.chosen));

    // Removing the chosen row removes its text from the index.
    repo.remove_lyrics(track, &server_origin, Some("en")).await.unwrap();
    assert!(fts_tracks(&db, "final").await.is_empty());
    assert!(repo.chosen_lyrics(track).await.unwrap().is_none());

    // Choosing another row puts its text back.
    repo.choose_lyrics(track, &LyricsOrigin::Lrclib, Some("en"))
        .await
        .unwrap();
    assert_eq!(fts_tracks(&db, "lanterns").await, vec![track]);
    assert!(fts_tracks(&db, "final").await.is_empty());
}

#[tokio::test]
async fn songs_to_analyse_are_on_this_device() {
    let db = open().await;
    let seeded = seed(&db).await;
    let repo = MediaRepo::new(db.clone());
    assert!(repo.pending_analysis(1, 10).await.unwrap().is_empty(), "online only");

    repo.save_download(DownloadRecord {
        version: seeded.version,
        state: DownloadState::Done,
        quality: Quality::Original,
        path: Some("songs/1.flac".to_owned()),
        bytes_done: 3,
        bytes_total: Some(3),
        error: None,
        created_at: 1,
    })
    .await
    .unwrap();
    let pending = repo.pending_analysis(1, 10).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].track, pending[0].version), (seeded.track, seeded.version));
    assert_eq!(pending[0].path, "songs/1.flac");

    // A file of the user counts too, and a song with two files comes once, with the first of them.
    let (source, track) = (seeded.source.0, seeded.track.0);
    db.write("a second file", move |tx| {
        tx.execute(
            "INSERT INTO track_versions(track_id, source_id, item, title, duration_ms, meta_json, codec, joined, path) \
             VALUES (?1, ?2, 'item-2', 'Song', 180_000, '{}', 'mp3', 2, '/music/song.mp3')",
            params![track, source],
        )
    })
    .await
    .unwrap();
    let pending = repo.pending_analysis(1, 10).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].path, "songs/1.flac");

    repo.save_analysis(TrackAnalysis {
        track: seeded.track,
        algo_version: 1,
        features: None,
        bpm: Some(120.0),
        beat_grid: None,
        key: None,
        loudness_lufs: Some(-9.0),
        silence_head_ms: None,
        silence_tail_ms: None,
        analysed_at: 5,
        peaks: Some(vec![127; 400]),
    })
    .await
    .unwrap();
    let row = repo.analysis(seeded.track).await.unwrap().unwrap();
    assert_eq!(row.peaks, Some(vec![127; 400]));
    assert!(repo.pending_analysis(1, 10).await.unwrap().is_empty(), "done");
    assert_eq!(
        repo.pending_analysis(2, 10).await.unwrap().len(),
        1,
        "a newer way to analyse asks again"
    );
}

#[tokio::test]
async fn portraits_and_collage_parts_stay_live_until_the_credit_changes() {
    use au_contracts::ids::ArtistId;
    use au_store::library::LibraryRepo;
    let db = open().await;
    let seeded = seed(&db).await;
    let source = seeded.source;
    let repo = MediaRepo::new(db.clone());
    let artist = db
        .write("credit", move |tx| {
            tx.execute(
                "INSERT INTO artists(name,sort_name,match_key) VALUES ('A & B','ab','a b')",
                [],
            )?;
            let artist = ArtistId(tx.last_insert_rowid());
            tx.execute(
                "INSERT INTO track_artists(track_id,position,artist_id) VALUES (?1,0,?2)",
                (seeded.track.0, artist.0),
            )?;
            Ok(artist)
        })
        .await
        .unwrap();
    assert_eq!(repo.artist_credits(source).await.unwrap(), [(artist, "A & B".into())]);
    let a = repo.ensure_cover(source, "one").await.unwrap();
    let b = repo.ensure_cover(source, "two").await.unwrap();
    let collage = repo.artist_collage(source, &[a, b]).await.unwrap();
    assert_eq!(
        repo.cover(collage).await.unwrap().unwrap().collage_parts().unwrap(),
        [a, b]
    );
    assert!(
        repo.set_artist_pictures(source, vec![(artist, Some(collage))])
            .await
            .unwrap()
    );
    assert!(repo.cover_usage().await.unwrap().is_none());
    db.write("synced", |tx| tx.execute("UPDATE sources SET last_sync_at=1", []))
        .await
        .unwrap();
    let (_, used) = repo.cover_usage().await.unwrap().unwrap();
    assert_eq!(used, [a, b, collage].into_iter().collect());
    assert_eq!(
        LibraryRepo::new(db.clone()).artists(0, 1).await.unwrap().items[0].cover,
        Some(collage)
    );
    repo.set_artist_pictures(source, vec![(artist, Some(a))]).await.unwrap();
    assert_eq!(repo.cover_usage().await.unwrap().unwrap().1, [a].into_iter().collect());
}

#[test]
fn paths_follow_the_folders_of_the_app() {
    let rt = FakeRuntime::new();
    rt.block_on(async {
        let db = open().await;
        let (old, new) = ("C:\\Users\\me\\data", "D:\\Aurestia\\data");
        let cache = "C:\\cache".to_owned();
        db.follow_folders(vec![old.into(), cache.clone()]).await.unwrap();
        let doc = |root: &str| {
            serde_json::json!({
                "art": format!("{root}/art/picked/a.webp"),
                "other": format!("{root}2/art.webp"),
                "slashes": format!("{}/downloads", root.replace('\\', "/")),
            })
            .to_string()
        };
        let text = doc(old);
        db.write::<()>("seed", move |tx| {
            for (key, path) in [
                ("a", "C:\\Users\\me\\data/x"),
                ("b", "C:/Users/me/data/x"),
                ("c", "C:\\cache/x"),
                ("d", "E:\\x"),
            ] {
                tx.execute(
                    "INSERT INTO cache_entries(key, kind, path, bytes, last_used_at) VALUES (?1, 'song', ?2, 1, 0)",
                    [key, path],
                )?;
            }
            tx.execute(
                "INSERT INTO home_presets(name, doc_json, active, updated_at) VALUES ('Mine', ?1, 1, 0)",
                [text],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        // Twice, as at the next start.
        for _ in 0..2 {
            db.follow_folders(vec![new.into(), cache.clone()]).await.unwrap();
        }
        let (paths, text) = db
            .read(|conn| {
                let paths = conn
                    .prepare("SELECT path FROM cache_entries ORDER BY key")?
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let text: String = conn.query_row("SELECT doc_json FROM home_presets", [], |row| row.get(0))?;
                Ok((paths, text))
            })
            .await
            .unwrap();
        assert_eq!(
            paths,
            ["D:\\Aurestia\\data/x", "D:/Aurestia/data/x", "C:\\cache/x", "E:\\x"]
        );
        let moved: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(moved["art"], "D:\\Aurestia\\data/art/picked/a.webp");
        assert_eq!(moved["other"], "C:\\Users\\me\\data2/art.webp");
        assert_eq!(moved["slashes"], "D:/Aurestia/data/downloads");
    });
}
