//! Library, query and settings handlers.
#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use au_contracts::engine::{
    AlbumFilter, AlbumSort, AlbumSortKey, CoverData, EngineApi, Intent, ItemOrigin, LibraryIntent, PlayStatus,
    PlayTarget, PlaybackSlice, Query, QueryResult, QueueIntent, RecentKind, SettingKey, SettingsIntent, Start,
    StatsRange, TrackFilter, TrackSort, TrackSortKey,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::library::{KeyedAlbum, KeyedName, KeyedTrack, LikeHook, Outgoing, Readings, StateField};
use au_contracts::model::{AudioFormat, Codec, PlaylistKind, ReplayGain, SyncState, Track};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, RemoteTrack, ScanSink, SourceConfig, SourceKind, StreamRequest, StreamSource,
    SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::spine::{Event, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::playlists::{NewPlaylist, PlaylistRepo};
use au_store::settings::SettingsRepo;
use au_store::sources::SourceRepo;
use au_store::state::{PlayRecord, StateRepo};
use au_testkit::{FakeAudio, FakeFiles, FakeLikes, FakePlatform, FakeRuntime, START};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

fn audio_format(codec: Codec) -> AudioFormat {
    match codec {
        Codec::Mp3 => AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(256),
        },
        _ => AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: None,
        },
    }
}

fn config(name: &str) -> SourceConfig {
    SourceConfig {
        id: SourceId(0),
        kind: SourceKind::Local,
        name: name.into(),
        enabled: true,
        priority: 0,
        base_url: None,
        username: None,
        options: serde_json::json!({}),
    }
}

fn keyed_unique(remote: &RemoteTrack) -> KeyedTrack {
    let artists: Vec<KeyedName> = remote
        .artists
        .iter()
        .map(|name| KeyedName {
            name: name.clone(),
            key: format!("artist|{}", name.to_lowercase()),
        })
        .collect();
    let album = remote.album.as_ref().map(|title| KeyedAlbum {
        title: title.clone(),
        key: format!("album|{title}"),
        artist: remote.album_artist.as_ref().map(|name| KeyedName {
            name: name.clone(),
            key: format!("artist|{}", name.to_lowercase()),
        }),
        compilation: remote.compilation.unwrap_or(false),
    });
    KeyedTrack {
        remote: remote.clone(),
        key: format!("track|{}", remote.item),
        sort_title: remote.title.to_lowercase(),
        artists,
        album,
        reading: String::new(),
    }
}

struct Song {
    item: String,
    title: String,
    artist: String,
    album: Option<String>,
    album_artist: Option<String>,
    year: Option<u16>,
    disc_no: Option<u16>,
    track_no: Option<u16>,
    duration_ms: u32,
    path: Option<String>,
    codec: Codec,
    added_at: i64,
    genres: Vec<String>,
}

impl Song {
    fn new(item: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            item: item.into(),
            title: title.into(),
            artist: "Test Artist".into(),
            album: None,
            album_artist: None,
            year: None,
            disc_no: None,
            track_no: None,
            duration_ms: 200_000,
            path: None,
            codec: Codec::Flac,
            added_at: 1_000,
            genres: vec!["Pop".into()],
        }
    }

    fn artist(mut self, artist: impl Into<String>) -> Self {
        self.artist = artist.into();
        self.album_artist = Some(self.artist.clone());
        self
    }

    fn album(mut self, album: impl Into<String>, year: u16, disc_no: u16, track_no: u16) -> Self {
        self.album = Some(album.into());
        if self.album_artist.is_none() {
            self.album_artist = Some(self.artist.clone());
        }
        self.year = Some(year);
        self.disc_no = Some(disc_no);
        self.track_no = Some(track_no);
        self
    }

    fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    fn codec(mut self, codec: Codec) -> Self {
        self.codec = codec;
        self
    }

    fn added_at(mut self, added_at: i64) -> Self {
        self.added_at = added_at;
        self
    }

    fn duration_ms(mut self, duration_ms: u32) -> Self {
        self.duration_ms = duration_ms;
        self
    }

    fn remote(&self) -> RemoteTrack {
        RemoteTrack {
            item: self.item.clone(),
            title: self.title.clone(),
            artists: vec![self.artist.clone()],
            album: self.album.clone(),
            album_artist: self.album_artist.clone(),
            disc_no: self.disc_no,
            track_no: self.track_no,
            year: self.year,
            genres: self.genres.clone(),
            duration_ms: self.duration_ms,
            format: audio_format(self.codec),
            size_bytes: Some(1_000),
            path: self.path.clone(),
            cover_key: self.album.as_ref().map(|album| format!("cover-{album}")),
            mbid_recording: None,
            mbid_album: None,
            gain: ReplayGain::default(),
            liked: Some(false),
            rating: Some(0),
            play_count: Some(0),
            last_played_at: None,
            added_at: Some(self.added_at),
            modified_at: Some(self.added_at),
            compilation: Some(false),
        }
    }

    fn keyed(&self, source: SourceId) -> KeyedTrack {
        au_library::matching::key_track(source, &self.remote(), None)
    }
}

struct Kit {
    rt: Arc<FakeRuntime>,
    platform: Arc<FakePlatform>,
    files: Arc<FakeFiles>,
    audio: Arc<FakeAudio>,
    db: Db,
}

impl Kit {
    fn new() -> Self {
        let rt = FakeRuntime::new();
        let db = rt
            .block_on(Db::open(
                DbConfig {
                    location: DbLocation::Memory,
                    readers: 1,
                },
                rt.clone(),
            ))
            .unwrap();
        let audio = FakeAudio::new(rt.clone());
        Self {
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            rt,
            audio,
            db,
        }
    }

    fn builder(&self) -> EngineBuilder {
        EngineBuilder {
            rt: self.rt.clone(),
            platform: self.platform.clone(),
            files: self.files.clone(),
            db: Some(self.db.clone()),
            net: None,
            audio: self.audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
    }

    fn engine(&self) -> Engine {
        self.builder().build()
    }

    fn engine_with_hooks(&self, likes: Option<Arc<dyn LikeHook>>, reading: Option<Arc<dyn Readings>>) -> Engine {
        let mut builder = self.builder();
        builder.hooks = Hooks {
            likes,
            reading,
            ..Hooks::default()
        };
        builder.build()
    }
}

fn add_source(kit: &Kit, name: &str) -> SourceId {
    kit.rt
        .block_on(SourceRepo::new(kit.db.clone()).add(config(name), 0))
        .unwrap()
}

fn seed(kit: &Kit, source: SourceId, songs: &[Song]) -> Vec<TrackId> {
    let keyed: Vec<KeyedTrack> = songs.iter().map(|song| song.keyed(source)).collect();
    let library = LibraryRepo::new(kit.db.clone());
    kit.rt.block_on(library.upsert(source, keyed)).unwrap();
    let mut by_item = BTreeMap::new();
    let mut offset = 0u32;
    loop {
        let page = kit
            .rt
            .block_on(library.tracks(TrackFilter::All, TrackSort::default(), offset, 500))
            .unwrap();
        let total = page.total;
        let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
        for track in page.items {
            for version in track.versions {
                if version.source == source {
                    by_item.insert(version.item, track.id);
                }
            }
        }
        offset = offset.saturating_add(count);
        if count == 0 || offset >= total {
            break;
        }
    }
    songs
        .iter()
        .map(|song| {
            *by_item
                .get(&song.item)
                .unwrap_or_else(|| panic!("no track was stored for {}", song.item))
        })
        .collect()
}

fn ask(kit: &Kit, engine: &Engine, query: Query) -> QueryResult {
    kit.rt.block_on(engine.query(query)).unwrap()
}

#[track_caller]
fn timed_query(kit: &Kit, engine: &Engine, query: Query) -> QueryResult {
    let started = Instant::now();
    let answer = kit.rt.block_on(engine.query(query));
    let elapsed = started.elapsed();
    if !cfg!(debug_assertions) {
        assert!(elapsed < Duration::from_millis(20), "a query took {elapsed:?}");
    }
    answer.unwrap()
}

fn dispatch(kit: &Kit, engine: &Engine, intent: Intent) {
    engine.dispatch(intent);
    kit.rt.run_until_idle();
}

fn playback_slice(engine: &Engine) -> PlaybackSlice {
    (**engine.slices().playback.borrow()).clone()
}

fn start_playing(kit: &Kit, engine: &Engine, track: &Track) -> u64 {
    let version = &track.versions[0];
    engine
        .cx(Part::Playback)
        .providers
        .put(Arc::new(CoverProvider { source: version.source }));
    dispatch(
        kit,
        engine,
        Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![track.id, track.id]),
            start: Start::First,
            shuffle: None,
        }),
    );
    let now = playback_slice(engine);
    assert_eq!(now.status, PlayStatus::Playing);
    assert_eq!(now.version, Some(version.id));
    assert_eq!(now.track.unwrap().id, track.id);
    now.play
}

fn expand_tracks(kit: &Kit, engine: &Engine, target: &PlayTarget) -> Vec<TrackId> {
    let library = engine.cx(Part::Playback).library();
    kit.rt
        .block_on(library.expand(target))
        .unwrap()
        .into_iter()
        .map(|entry| entry.track)
        .collect()
}

fn parent_folder(path: &str) -> String {
    let normalized = path.trim_matches('/');
    match normalized.rsplit_once('/') {
        Some((parent, _)) => parent.to_owned(),
        None => String::new(),
    }
}

const COVER_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d,
    0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

struct CoverProvider {
    source: SourceId,
}

fn not_used<'a, T: 'a>() -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not used")) })
}

impl MediaProvider for CoverProvider {
    fn source(&self) -> SourceId {
        self.source
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        not_used()
    }

    fn scan<'a>(&'a self, _: Option<SyncCursor>, _: &'a mut dyn ScanSink) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        not_used()
    }

    fn resolve<'a>(&'a self, item: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async move { Ok(StreamSource::File { path: item.into() }) })
    }

    fn cover<'a>(&'a self, _: &'a str, _: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async { Ok(COVER_PNG.to_vec()) })
    }
}

struct ConflictOnce {
    calls: Mutex<usize>,
}

impl ConflictOnce {
    fn new() -> Arc<Self> {
        Arc::new(Self { calls: Mutex::new(0) })
    }

    fn calls(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}

impl LikeHook for ConflictOnce {
    fn outgoing(&self, _: TrackId, field: StateField) -> BoxFut<'_, Result<Vec<Outgoing>, CoreError>> {
        let out = {
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            if *calls == 1 {
                vec![Outgoing {
                    version: VersionId(999_999),
                    source: SourceId(999),
                    item: "stale".into(),
                    field,
                }]
            } else {
                Vec::new()
            }
        };
        Box::pin(async move { Ok(out) })
    }

    fn scanned(&self, _: SourceId, _: Vec<String>, _: UnixMs) -> BoxFut<'_, Result<bool, CoreError>> {
        Box::pin(async { Ok(true) })
    }
}

#[test]
fn recent_likes_follow_heart_time_not_import_order() {
    let kit = Kit::new();
    let source = add_source(&kit, "Generated");
    let ids = seed(&kit, source, &[Song::new("a", "A"), Song::new("b", "B")]);
    let state = StateRepo::new(kit.db.clone());
    for (id, at) in [(ids[1], 100), (ids[0], 200)] {
        kit.rt
            .block_on(state.set_state(vec![id], StateField::Liked { on: true }, Vec::new(), at))
            .unwrap();
    }
    let engine = kit.engine();
    let QueryResult::Recent(items) = ask(
        &kit,
        &engine,
        Query::Recent {
            what: RecentKind::Liked,
            limit: 1,
        },
    ) else {
        panic!("expected likes")
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].at, 200);
    assert_eq!(items[0].track.as_ref().unwrap().id, ids[0]);
}

#[test]
fn every_own_query_answers() {
    let kit = Kit::new();
    let source = add_source(&kit, "Generated");
    let count = if cfg!(debug_assertions) { 2_000 } else { 50_000 };
    let remotes = au_testkit::library(7, count);
    let folder_path = parent_folder(remotes[0].path.as_deref().unwrap_or_default());
    let keyed: Vec<KeyedTrack> = remotes.iter().map(keyed_unique).collect();
    let stats = kit
        .rt
        .block_on(LibraryRepo::new(kit.db.clone()).upsert(source, keyed))
        .unwrap();
    assert_eq!(stats.new_tracks as usize, count);
    drop(remotes);

    let engine = kit.engine();
    engine.cx(Part::Query).providers.put(Arc::new(CoverProvider { source }));
    kit.rt.run_until_idle();

    let QueryResult::Tracks(page) = timed_query(
        &kit,
        &engine,
        Query::Tracks {
            filter: TrackFilter::All,
            sort: TrackSort {
                by: TrackSortKey::Title,
                descending: false,
            },
            offset: 0,
            limit: 600,
        },
    ) else {
        panic!("expected tracks");
    };
    assert_eq!(page.total as usize, count);
    assert_eq!(page.items.len(), 500, "limit is capped at 500");
    assert_eq!(page.offset, 0);
    let first_id = page.items[0].id;
    let second_id = page.items[1].id;
    let first_title = page.items[0].title.clone();
    let track_cover = page.items.iter().find_map(|track| track.cover);

    let QueryResult::Albums(albums) = timed_query(
        &kit,
        &engine,
        Query::Albums {
            filter: AlbumFilter::All,
            sort: AlbumSort {
                by: AlbumSortKey::Title,
                descending: false,
            },
            offset: 0,
            limit: 600,
        },
    ) else {
        panic!("expected albums");
    };
    assert!(albums.total > 0);
    let album_count = u32::try_from(albums.items.len()).unwrap_or(u32::MAX);
    assert_eq!(album_count, albums.total.min(500));
    let album_id = albums.items[0].id;
    let cover_id = track_cover
        .or_else(|| albums.items.iter().find_map(|album| album.cover))
        .expect("a cover");

    let QueryResult::Artists(artists) = timed_query(&kit, &engine, Query::Artists { offset: 0, limit: 600 }) else {
        panic!("expected artists");
    };
    assert!(artists.total > 0);
    let artist_count = u32::try_from(artists.items.len()).unwrap_or(u32::MAX);
    assert_eq!(artist_count, artists.total.min(500));
    let artist_id = artists.items[0].id;

    let QueryResult::Album(detail) = timed_query(&kit, &engine, Query::Album { id: album_id }) else {
        panic!("expected album");
    };
    assert_eq!(detail.album.id, album_id);
    assert!(!detail.discs.is_empty());

    let QueryResult::Artist(detail) = timed_query(&kit, &engine, Query::Artist { id: artist_id }) else {
        panic!("expected artist");
    };
    assert_eq!(detail.artist.id, artist_id);

    let playlists = PlaylistRepo::new(kit.db.clone());
    let playlist_id = kit
        .rt
        .block_on(playlists.create(NewPlaylist::manual("Test"), 0))
        .unwrap();
    kit.rt
        .block_on(playlists.insert_at(playlist_id, 0, first_id, 0))
        .unwrap();
    let QueryResult::Playlists(list) = timed_query(&kit, &engine, Query::Playlists) else {
        panic!("expected playlists");
    };
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, playlist_id);
    let QueryResult::Tracks(items) = timed_query(
        &kit,
        &engine,
        Query::PlaylistItems {
            id: playlist_id,
            offset: 0,
            limit: 600,
        },
    ) else {
        panic!("expected playlist items");
    };
    assert_eq!(items.total, 1);
    assert_eq!(items.items.len(), 1);
    assert_eq!(items.items[0].id, first_id);

    let QueryResult::Folder(folder) = timed_query(
        &kit,
        &engine,
        Query::Folder {
            source,
            path: folder_path,
            offset: 0,
            limit: 600,
        },
    ) else {
        panic!("expected folder");
    };
    assert!(!folder.tracks.items.is_empty());
    assert!(folder.tracks.items.len() <= 500);

    let QueryResult::Search(hits) = timed_query(
        &kit,
        &engine,
        Query::Search {
            text: first_title,
            limit: 600,
        },
    ) else {
        panic!("expected search");
    };
    assert!(hits.tracks.len() <= 500);
    assert!(hits.tracks.iter().any(|track| track.id == first_id));

    for what in [RecentKind::Added, RecentKind::Played, RecentKind::OnThisDay] {
        let QueryResult::Recent(items) = timed_query(&kit, &engine, Query::Recent { what, limit: 600 }) else {
            panic!("expected recent items");
        };
        assert!(items.len() <= 500);
        if matches!(what, RecentKind::Added) {
            assert!(!items.is_empty());
        }
    }

    kit.rt
        .block_on(StateRepo::new(kit.db.clone()).add_bookmark(first_id, 1_000, None, "Mark".into(), String::new(), 1))
        .unwrap();
    let QueryResult::Bookmarks(marks) = timed_query(&kit, &engine, Query::Bookmarks { track: None }) else {
        panic!("expected bookmarks");
    };
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].track, first_id);

    let QueryResult::Stats(report) = timed_query(&kit, &engine, Query::Stats { range: StatsRange::All }) else {
        panic!("expected stats");
    };
    assert_eq!(report.by_hour.len(), 24);
    assert_eq!(report.plays, 0);

    let QueryResult::Cover(data) = timed_query(&kit, &engine, Query::Cover { id: cover_id, px: 200 }) else {
        panic!("expected cover");
    };
    match data {
        CoverData::Path(path) => assert!(path.contains("covers")),
        CoverData::Bytes(bytes) => assert!(!bytes.is_empty()),
        _ => panic!("expected cover data"),
    }

    let QueryResult::Tracks(page) = timed_query(
        &kit,
        &engine,
        Query::TracksByIds {
            ids: vec![second_id, first_id],
        },
    ) else {
        panic!("expected tracks");
    };
    assert_eq!(page.total, 2);
    assert_eq!(
        page.items.iter().map(|track| track.id).collect::<Vec<_>>(),
        vec![second_id, first_id]
    );

    let no_db = EngineBuilder {
        db: None,
        ..kit.builder()
    }
    .build();
    for query in [
        Query::Playlists,
        Query::Stats { range: StatsRange::All },
        Query::Search {
            text: "anything".into(),
            limit: 10,
        },
    ] {
        let error = kit.rt.block_on(no_db.query(query)).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported, "no database, no panic");
    }
    no_db.dispatch(Intent::Library(LibraryIntent::SetLiked {
        what: PlayTarget::Liked,
        on: true,
    }));
    kit.rt.run_until_idle();
}

#[test]
fn like_updates_list_and_player() {
    let kit = Kit::new();
    let source = add_source(&kit, "Likes");
    let songs: Vec<Song> = (0u32..200)
        .map(|index| Song::new(format!("item-{index}"), format!("Song {index:03}")).added_at(1_000 + i64::from(index)))
        .collect();
    let ids = seed(&kit, source, &songs);
    let likes = FakeLikes::new();
    let hook: Arc<dyn LikeHook> = likes.clone();
    let engine = kit.engine_with_hooks(Some(hook), None);
    kit.rt.run_until_idle();

    let QueryResult::Tracks(page) = ask(
        &kit,
        &engine,
        Query::Tracks {
            filter: TrackFilter::All,
            sort: TrackSort {
                by: TrackSortKey::Title,
                descending: false,
            },
            offset: 0,
            limit: 500,
        },
    ) else {
        panic!("expected tracks");
    };
    assert_eq!(page.total, 200);
    let playing = page.items[0].clone();
    let playing_id = playing.id;
    start_playing(&kit, &engine, &playing);
    let mut library = engine.slices().library.clone();
    let mut playback = engine.slices().playback.clone();
    let _ = library.borrow_and_update();
    let _ = playback.borrow_and_update();

    let before = engine.slices().library.borrow().revision;
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![playing_id]),
            on: true,
        }),
    );
    assert_eq!(engine.slices().library.borrow().revision, before + 1);
    assert!(library.has_changed().unwrap());
    assert!(playback.has_changed().unwrap());
    assert!(playback_slice(&engine).track.unwrap().state.liked);
    let _ = library.borrow_and_update();
    let _ = playback.borrow_and_update();
    assert_eq!(likes.calls().len(), 1);

    let before = engine.slices().library.borrow().revision;
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![playing_id]),
            on: false,
        }),
    );
    assert_eq!(engine.slices().library.borrow().revision, before + 1);
    assert!(!playback_slice(&engine).track.unwrap().state.liked);
    let _ = library.borrow_and_update();
    let _ = playback.borrow_and_update();
    assert_eq!(likes.calls().len(), 2);

    let before = engine.slices().library.borrow().revision;
    let calls_before = likes.calls().len();
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(ids.clone()),
            on: true,
        }),
    );
    assert_eq!(
        engine.slices().library.borrow().revision,
        before + 1,
        "200 songs are one change"
    );
    assert!(library.has_changed().unwrap());
    assert!(playback.has_changed().unwrap());
    assert!(playback_slice(&engine).track.unwrap().state.liked);
    assert_eq!(likes.calls().len(), calls_before + 200);
    let QueryResult::Tracks(liked) = ask(
        &kit,
        &engine,
        Query::Tracks {
            filter: TrackFilter::Liked,
            sort: TrackSort::default(),
            offset: 0,
            limit: 500,
        },
    ) else {
        panic!("expected tracks");
    };
    assert_eq!(liked.total, 200);
    let _ = library.borrow_and_update();
    let _ = playback.borrow_and_update();

    let before = engine.slices().library.borrow().revision;
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetRating {
            what: PlayTarget::Tracks(ids),
            rating: Some(4),
        }),
    );
    assert_eq!(engine.slices().library.borrow().revision, before + 1);
    assert_eq!(playback_slice(&engine).track.unwrap().state.rating, Some(4));
    assert!(library.has_changed().unwrap());
    assert!(playback.has_changed().unwrap());

    let kit = Kit::new();
    let source = add_source(&kit, "Retry");
    let ids = seed(&kit, source, &[Song::new("retry", "Retry Song")]);
    let conflict = ConflictOnce::new();
    let hook: Arc<dyn LikeHook> = conflict.clone();
    let engine = kit.engine_with_hooks(Some(hook), None);
    kit.rt.run_until_idle();
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(ids.clone()),
            on: true,
        }),
    );
    assert_eq!(conflict.calls(), 2);
    let QueryResult::Tracks(page) = ask(&kit, &engine, Query::TracksByIds { ids: vec![ids[0]] }) else {
        panic!("expected tracks");
    };
    assert!(page.items[0].state.liked);
}

#[test]
fn live_result_can_be_liked() {
    let kit = Kit::new();
    let source = add_source(&kit, "Live");
    let engine = kit.engine();
    kit.rt.run_until_idle();
    let first = Song::new("live-a", "Live One").album("Live Album", 2024, 1, 1).remote();
    let saved_likes = || {
        let QueryResult::SourceLikes(likes) = ask(
            &kit,
            &engine,
            Query::SourceLikes {
                source,
                items: vec![first.item.clone(), "unknown".into()],
            },
        ) else {
            panic!("expected local like state")
        };
        likes
    };
    assert!(saved_likes().is_empty());
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Remote {
                source,
                items: vec![first.clone()],
            },
            on: true,
        }),
    );
    assert_eq!(
        saved_likes(),
        std::collections::BTreeMap::from([(first.item.clone(), true)])
    );
    let QueryResult::Tracks(page) = ask(
        &kit,
        &engine,
        Query::Tracks {
            filter: TrackFilter::All,
            sort: TrackSort::default(),
            offset: 0,
            limit: 500,
        },
    ) else {
        panic!("expected tracks");
    };
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].title, "Live One");
    assert!(page.items[0].state.liked);
    assert_eq!(engine.slices().library.borrow().tracks, 1);
    let stored_id = page.items[0].id;

    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetRating {
            what: PlayTarget::Remote {
                source,
                items: vec![first],
            },
            rating: Some(4),
        }),
    );
    let QueryResult::Tracks(page) = ask(
        &kit,
        &engine,
        Query::Tracks {
            filter: TrackFilter::All,
            sort: TrackSort::default(),
            offset: 0,
            limit: 500,
        },
    ) else {
        panic!("expected tracks");
    };
    assert_eq!(page.total, 1, "the stored live result is used again");
    assert_eq!(page.items[0].id, stored_id);
    assert_eq!(page.items[0].state.rating, Some(4));
    assert!(page.items[0].state.liked);

    let mut second = Song::new("live-b", "Live Two").album("Live Album", 2024, 1, 2).remote();
    second.added_at = None;
    let now = kit.rt.unix_ms();
    let library = engine.cx(Part::Playback).library();
    let entries = kit
        .rt
        .block_on(library.expand(&PlayTarget::Remote {
            source,
            items: vec![second],
        }))
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].origin, ItemOrigin::Context);
    let added = entries[0].track;
    assert_ne!(added, stored_id);
    let track = kit.rt.block_on(library.track(added)).unwrap();
    assert_eq!(track.title, "Live Two");
    assert_eq!(track.state.added_at, now, "a song without a date is added now");
    let QueryResult::Tracks(page) = ask(
        &kit,
        &engine,
        Query::Tracks {
            filter: TrackFilter::All,
            sort: TrackSort::default(),
            offset: 0,
            limit: 500,
        },
    ) else {
        panic!("expected tracks");
    };
    assert_eq!(page.total, 2);
    assert_eq!(engine.slices().library.borrow().tracks, 2);
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![added]),
            on: true,
        }),
    );
    let QueryResult::Tracks(page) = ask(&kit, &engine, Query::TracksByIds { ids: vec![added] }) else {
        panic!("expected tracks");
    };
    assert!(page.items[0].state.liked);
}

#[test]
fn merge_and_split_follow_playback() {
    let kit = Kit::new();
    let source = add_source(&kit, "Merge");
    let songs = vec![
        Song::new("keep", "Lantern Alpha").album("Keep Album", 2010, 1, 1),
        Song::new("merge", "Harbor Beta").album("Harbor Album", 2020, 1, 1),
    ];
    let ids = seed(&kit, source, &songs);
    let engine = kit.engine();
    kit.rt.run_until_idle();
    let repo = LibraryRepo::new(kit.db.clone());
    let merge_track = kit.rt.block_on(repo.track(ids[1])).unwrap();
    let version = merge_track.versions[0].id;
    let play = start_playing(&kit, &engine, &merge_track);
    let initial = engine.slices().queue.borrow().clone();
    kit.rt.advance_ms(1_250);
    kit.audio.report_position();
    kit.rt.run_until_idle();
    let heard = playback_slice(&engine).position_ms;
    assert!(heard > 0);
    let current = initial.current.as_ref().unwrap().ordinal;
    let before_revision = engine.slices().library.borrow().revision;
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::MergeTracks {
            keep: ids[0],
            merge: ids[1],
        }),
    );
    let playing = playback_slice(&engine);
    let track = playing.track.as_ref().expect("a playing song");
    assert_eq!(track.id, ids[0]);
    assert_eq!(
        (playing.play, playing.status, playing.version),
        (play, PlayStatus::Playing, Some(version))
    );
    let joined = engine.slices().queue.borrow().clone();
    assert_eq!(joined.current.as_ref().unwrap().ordinal, current);
    assert_eq!(joined.current.as_ref().unwrap().track, ids[0]);
    assert_eq!(joined.next[0].track, ids[0]);
    assert!(joined.revision > initial.revision);
    assert_eq!(track.versions.len(), 2);
    assert!(engine.slices().library.borrow().revision > before_revision);
    assert_eq!(engine.slices().library.borrow().tracks, 1);

    let before_revision = engine.slices().library.borrow().revision;
    dispatch(&kit, &engine, Intent::Library(LibraryIntent::SplitVersion { version }));
    let playing = playback_slice(&engine);
    let track = playing.track.as_ref().expect("a playing song");
    assert_ne!(track.id, ids[0]);
    let split = engine.slices().queue.borrow().clone();
    assert_eq!(split.current.as_ref().unwrap().ordinal, current);
    assert_eq!(split.current.as_ref().unwrap().track, track.id);
    assert_eq!(split.next[0].track, ids[0]);
    assert!(split.revision > joined.revision);
    kit.audio.report_position();
    kit.rt.run_until_idle();
    assert_eq!(playback_slice(&engine).track.unwrap().id, track.id);
    assert_eq!(playback_slice(&engine).position_ms, heard);
    assert_eq!(
        kit.audio
            .calls()
            .iter()
            .filter(|call| matches!(call, au_testkit::AudioCall::Load { .. }))
            .count(),
        1
    );
    kit.audio.finish_current();
    kit.rt.run_until_idle();
    assert_eq!(playback_slice(&engine).track.unwrap().id, ids[0]);
    assert_ne!(playback_slice(&engine).version, Some(version));
    assert_eq!(track.versions.len(), 1);
    assert_eq!(track.versions[0].id, version);
    assert_eq!(
        (playing.play, playing.status, playing.version),
        (play, PlayStatus::Playing, Some(version))
    );
    assert!(engine.slices().library.borrow().revision > before_revision);
    assert_eq!(engine.slices().library.borrow().tracks, 2);
}

#[test]
fn expand_targets() {
    let kit = Kit::new();
    let source = add_source(&kit, "Targets");
    let songs = vec![
        Song::new("earlier-1", "Earlier One")
            .artist("The Artist")
            .album("Earlier Album", 2000, 1, 1),
        Song::new("later-1", "Later One")
            .artist("The Artist")
            .album("Later Album", 2020, 1, 1),
        Song::new("later-2", "Later Two")
            .artist("The Artist")
            .album("Later Album", 2020, 1, 2),
        Song::new("later-3", "Later Three")
            .artist("The Artist")
            .album("Later Album", 2020, 2, 1),
        Song::new("earlier-2", "Earlier Two")
            .artist("The Artist")
            .album("Earlier Album", 2000, 1, 2),
        Song::new("folder-root", "Folder Root")
            .artist("Folder Band")
            .path("/music/folder/root.flac"),
        Song::new("folder-sub", "Folder Sub")
            .artist("Folder Band")
            .path("/music/folder/sub/sub.flac"),
        Song::new("folder-deep", "Folder Deep")
            .artist("Folder Band")
            .path("/music/folder/sub/deep/deep.flac"),
        Song::new("folder-out", "Folder Out")
            .artist("Folder Band")
            .path("/music/other/out.flac"),
        Song::new("like-old", "Like Old").artist("Like Band").added_at(100),
        Song::new("like-mid", "Like Mid").artist("Like Band").added_at(200),
        Song::new("like-new", "Like New").artist("Like Band").added_at(300),
    ];
    let ids = seed(&kit, source, &songs);
    let engine = kit.engine();
    kit.rt.run_until_idle();

    let QueryResult::Artists(artists) = ask(&kit, &engine, Query::Artists { offset: 0, limit: 100 }) else {
        panic!("expected artists");
    };
    let artist_id = artists
        .items
        .iter()
        .find(|artist| artist.name == "The Artist")
        .expect("the artist")
        .id;
    let QueryResult::Albums(albums) = ask(
        &kit,
        &engine,
        Query::Albums {
            filter: AlbumFilter::Artist(artist_id),
            sort: AlbumSort::default(),
            offset: 0,
            limit: 100,
        },
    ) else {
        panic!("expected albums");
    };
    let earlier = albums
        .items
        .iter()
        .find(|album| album.title == "Earlier Album")
        .expect("the earlier album")
        .id;
    let later = albums
        .items
        .iter()
        .find(|album| album.title == "Later Album")
        .expect("the later album")
        .id;

    assert_eq!(
        expand_tracks(&kit, &engine, &PlayTarget::Album(earlier)),
        vec![ids[0], ids[4]]
    );
    assert_eq!(
        expand_tracks(&kit, &engine, &PlayTarget::Album(later)),
        vec![ids[1], ids[2], ids[3]]
    );
    assert_eq!(
        expand_tracks(&kit, &engine, &PlayTarget::Artist(artist_id)),
        vec![ids[0], ids[4], ids[1], ids[2], ids[3]]
    );
    assert_eq!(
        expand_tracks(
            &kit,
            &engine,
            &PlayTarget::Folder {
                source,
                path: "music/folder".into(),
            },
        ),
        vec![ids[5], ids[6], ids[7]]
    );

    let playlists = PlaylistRepo::new(kit.db.clone());
    let playlist_id = kit.rt.block_on(playlists.create(NewPlaylist::manual("P"), 0)).unwrap();
    kit.rt.block_on(playlists.insert_at(playlist_id, 0, ids[3], 0)).unwrap();
    kit.rt.block_on(playlists.insert_at(playlist_id, 1, ids[0], 0)).unwrap();
    assert_eq!(
        expand_tracks(&kit, &engine, &PlayTarget::Playlist(playlist_id)),
        vec![ids[3], ids[0]]
    );

    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![ids[9], ids[10], ids[11]]),
            on: true,
        }),
    );
    assert_eq!(
        expand_tracks(&kit, &engine, &PlayTarget::Liked),
        vec![ids[11], ids[10], ids[9]]
    );

    kit.rt.advance_ms(200);
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![ids[9]]),
            on: false,
        }),
    );
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![ids[9]]),
            on: true,
        }),
    );
    assert_eq!(
        expand_tracks(&kit, &engine, &PlayTarget::Liked),
        vec![ids[9], ids[11], ids[10]]
    );
    assert_eq!(
        expand_tracks(
            &kit,
            &engine,
            &PlayTarget::Tracks(vec![ids[2], TrackId(999_999), ids[2], ids[0]])
        ),
        vec![ids[2], ids[2], ids[0]]
    );

    let library = engine.cx(Part::Playback).library();
    let stored = kit.rt.block_on(library.track(ids[0])).unwrap();
    assert_eq!(stored.title, "Earlier One");
    let missing = kit.rt.block_on(library.track(TrackId(999_999))).unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

#[test]
fn artist_target_uses_song_credits_and_includes_singles() {
    let kit = Kit::new();
    let source = add_source(&kit, "Credits");
    let mut first = Song::new("duet", "Duet")
        .artist("Guest")
        .album("Collection", 2010, 1, 1);
    let mut second = Song::new("another", "Another")
        .artist("Other")
        .album("Collection", 2010, 1, 2);
    first.album_artist = Some("Various Artists".into());
    second.album_artist = first.album_artist.clone();
    let ids = seed(
        &kit,
        source,
        &[first, second, Song::new("single", "Single").artist("Guest")],
    );
    let engine = kit.engine();
    kit.rt.run_until_idle();
    let track = kit.rt.block_on(LibraryRepo::new(kit.db.clone()).track(ids[0])).unwrap();
    let artist = track.artists[0].id;
    assert_eq!(
        expand_tracks(&kit, &engine, &PlayTarget::Artist(artist)),
        vec![ids[0], ids[2]]
    );
    assert_eq!(
        expand_tracks(
            &kit,
            &engine,
            &PlayTarget::List {
                filter: TrackFilter::All,
                sort: TrackSort {
                    by: TrackSortKey::Title,
                    descending: true
                }
            }
        ),
        vec![ids[2], ids[0], ids[1]]
    );
}

#[test]
fn setting_change_reaches_listeners() {
    let kit = Kit::new();
    let repo = SettingsRepo::new(kit.db.clone());
    kit.rt
        .block_on(repo.set(SettingKey::PlaybackAutoplay, serde_json::json!(true)))
        .unwrap();
    let engine = kit.engine();
    kit.rt.run_until_idle();
    assert!(
        engine.slices().settings.borrow().autoplay(),
        "settings are read before the first screen"
    );
    let mut settings = engine.slices().settings.clone();
    let _ = settings.borrow_and_update();

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::PlaybackAutoplay,
            value: serde_json::json!(false),
        }),
    );
    assert!(settings.has_changed().unwrap());
    assert!(!engine.slices().settings.borrow().autoplay());
    let _ = settings.borrow_and_update();
    assert_eq!(
        kit.rt.block_on(repo.get(SettingKey::PlaybackAutoplay)).unwrap(),
        serde_json::json!(false)
    );

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::PlaybackAutoplay,
            value: serde_json::json!(false),
        }),
    );
    assert!(!settings.has_changed().unwrap(), "the same value changes nothing");

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::ThemeContrast,
            value: serde_json::json!(50),
        }),
    );
    assert!(settings.has_changed().unwrap());
    assert_eq!(engine.slices().settings.borrow().theme_contrast(), 50);
    let _ = settings.borrow_and_update();

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Reset {
            key: SettingKey::ThemeContrast,
        }),
    );
    assert!(settings.has_changed().unwrap());
    assert_eq!(engine.slices().settings.borrow().theme_contrast(), 0);
    let _ = settings.borrow_and_update();

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Reset {
            key: SettingKey::ThemeContrast,
        }),
    );
    assert!(
        !settings.has_changed().unwrap(),
        "resetting the default changes nothing"
    );

    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::PlaybackAutoplay,
            value: serde_json::json!("yes"),
        }),
    );
    assert!(!settings.has_changed().unwrap(), "a wrong value is refused");
    assert_eq!(
        kit.rt.block_on(repo.get(SettingKey::PlaybackAutoplay)).unwrap(),
        serde_json::json!(false)
    );
}

#[test]
fn artist_counts_follow_visible_versions() {
    let kit = Kit::new();
    let a = add_source(&kit, "First");
    let b = add_source(&kit, "Second");
    let first = seed(&kit, a, &[Song::new("one", "Same").album("First", 2010, 1, 1)])[0];
    let other = seed(&kit, b, &[Song::new("two", "Different").album("Second", 2011, 1, 1)])[0];
    let repo = LibraryRepo::new(kit.db.clone());
    let version = kit.rt.block_on(repo.track(other)).unwrap().versions[0].id;
    let counts = || {
        let page = kit.rt.block_on(repo.artists(0, 10)).unwrap();
        page.items
            .into_iter()
            .map(|artist| (artist.track_count, artist.album_count))
            .collect::<Vec<_>>()
    };
    assert_eq!(counts(), [(2, 2)]);
    kit.rt.block_on(repo.join(first, other)).unwrap();
    assert_eq!(counts(), [(1, 2)]);
    kit.rt.block_on(repo.set_enabled(b, false)).unwrap();
    assert_eq!(counts(), [(1, 1)]);
    kit.rt.block_on(repo.set_enabled(a, false)).unwrap();
    assert!(counts().is_empty());
    kit.rt.block_on(repo.set_enabled(a, true)).unwrap();
    kit.rt.block_on(repo.set_enabled(b, true)).unwrap();
    assert_eq!(counts(), [(1, 2)]);
    kit.rt.block_on(repo.split(version)).unwrap();
    assert_eq!(counts(), [(2, 2)]);
    // The split pins the second recording. Only its album goes away with the source.
    kit.rt.block_on(repo.remove_source(b)).unwrap();
    assert_eq!(counts(), [(2, 1)]);
    let c = add_source(&kit, "Unpinned");
    seed(&kit, c, &[Song::new("three", "Temporary")]);
    assert_eq!(counts(), [(3, 1)]);
    kit.rt.block_on(repo.remove_source(c)).unwrap();
    assert_eq!(counts(), [(2, 1)]);
}

#[test]
fn a_source_that_is_off_leaves_only_what_was_kept() {
    let kit = Kit::new();
    let plugin = add_source(&kit, "Plugin");
    let other = add_source(&kit, "Folder");
    let songs = seed(
        &kit,
        plugin,
        &[
            Song::new("loved", "Loved"),
            Song::new("listed", "Listed"),
            Song::new("mixed", "Mixed"),
            Song::new("theirs", "Theirs"),
            Song::new("plain", "Plain"),
        ],
    );
    seed(&kit, other, &[Song::new("own", "Own")]);
    let library = LibraryRepo::new(kit.db.clone());
    let playlists = PlaylistRepo::new(kit.db.clone());
    let list = |kind, source, track: TrackId| {
        let new = NewPlaylist {
            name: "List".into(),
            kind,
            source,
            sync: SyncState::LocalOnly,
            rules: None,
        };
        let id = kit.rt.block_on(playlists.create(new, 1)).unwrap();
        kit.rt.block_on(playlists.insert_at(id, 0, track, 1)).unwrap();
        id
    };
    let mine = list(PlaylistKind::Manual, None, songs[1]);
    list(PlaylistKind::Mix, None, songs[2]);
    list(PlaylistKind::Manual, Some(plugin), songs[3]);
    let like = |on: bool| {
        let likes = StateRepo::new(kit.db.clone());
        let change = likes.set_state(vec![songs[0]], StateField::Liked { on }, Vec::new(), 1);
        kit.rt.block_on(change).unwrap();
    };
    like(true);
    let shown = || {
        let page = library.tracks(TrackFilter::All, TrackSort::default(), 0, 20);
        let mut titles: Vec<String> = kit
            .rt
            .block_on(page)
            .unwrap()
            .items
            .into_iter()
            .map(|t| t.title)
            .collect();
        titles.sort();
        titles
    };
    for (at, song) in [(1, songs[0]), (2, songs[4])] {
        let play = PlayRecord {
            track: song,
            source: Some(plugin),
            started_at: at,
            played_ms: 60_000,
            completed: true,
            device: "here".into(),
        };
        kit.rt
            .block_on(StateRepo::new(kit.db.clone()).record_play(play))
            .unwrap();
    }
    let heard = || {
        let page = kit.rt.block_on(StateRepo::new(kit.db.clone()).history(0, 10)).unwrap();
        (page.total, page.items.iter().map(|item| item.track).collect::<Vec<_>>())
    };
    assert_eq!(heard(), (2, vec![songs[4], songs[0]]));
    let all = ["Listed", "Loved", "Mixed", "Own", "Plain", "Theirs"];
    assert_eq!(shown(), all);

    kit.rt.block_on(library.set_enabled(plugin, false)).unwrap();
    assert_eq!(shown(), ["Listed", "Loved", "Own"]);
    assert_eq!(heard(), (1, vec![songs[0]]), "nor among the songs played lately");
    assert!(
        kit.rt.block_on(library.track(songs[0])).unwrap().versions.is_empty(),
        "it is there, but faint"
    );
    let keep = |on: bool| {
        let settings = SettingsRepo::new(kit.db.clone());
        let change = settings.set(SettingKey::LibraryKeepWhenOff, on.into());
        kit.rt.block_on(change).unwrap();
    };
    keep(false);
    assert_eq!(shown(), ["Own"], "the listener wants none of it");
    like(false);
    like(true);
    assert_eq!(shown(), ["Own"], "also not when it is liked now");
    keep(true);
    assert_eq!(shown(), ["Listed", "Loved", "Own"]);
    like(false);
    assert_eq!(shown(), ["Listed", "Own"], "no favourite any more");
    kit.rt.block_on(playlists.delete(mine)).unwrap();
    assert_eq!(shown(), ["Own"], "and in no playlist");

    kit.rt.block_on(library.set_enabled(plugin, true)).unwrap();
    assert_eq!(shown(), all, "nothing was lost");
}

#[test]
fn split_and_merge_version() {
    let kit = Kit::new();
    let source = add_source(&kit, "Search");
    let songs = vec![
        Song::new("keep", "Lantern Alpha")
            .album("Keep Album", 2010, 1, 1)
            .codec(Codec::Mp3),
        Song::new("merge", "Harbor Beta")
            .album("Harbor Album", 2020, 1, 1)
            .codec(Codec::Flac),
    ];
    let ids = seed(&kit, source, &songs);
    let repo = LibraryRepo::new(kit.db.clone());
    let merge_version = kit.rt.block_on(repo.track(ids[1])).unwrap().versions[0].id;
    let engine = kit.engine();
    kit.rt.run_until_idle();
    let search = |text: &str| -> Vec<TrackId> {
        let QueryResult::Search(hits) = ask(
            &kit,
            &engine,
            Query::Search {
                text: text.into(),
                limit: 50,
            },
        ) else {
            panic!("expected search");
        };
        hits.tracks.into_iter().map(|track| track.id).collect()
    };
    assert!(search("Lantern").contains(&ids[0]));
    assert!(search("Harbor").contains(&ids[1]));

    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::MergeTracks {
            keep: ids[0],
            merge: ids[1],
        }),
    );
    let merged = kit.rt.block_on(repo.track(ids[0])).unwrap();
    assert_eq!(merged.title, "Harbor Beta", "the better version shows");
    assert_eq!(merged.versions.len(), 2);
    assert!(search("Lantern").is_empty(), "the old title left the search list");
    assert_eq!(search("Harbor"), vec![ids[0]]);

    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::SplitVersion { version: merge_version }),
    );
    let keep = kit.rt.block_on(repo.track(ids[0])).unwrap();
    assert_eq!(keep.title, "Lantern Alpha");
    assert_eq!(keep.versions.len(), 1);
    let harbor = search("Harbor");
    assert_eq!(harbor.len(), 1, "only the split song carries the moved version now");
    let new_id = harbor[0];
    assert_ne!(new_id, ids[0]);
    assert_ne!(new_id, ids[1]);
    let split = kit.rt.block_on(repo.track(new_id)).unwrap();
    assert_eq!(split.title, "Harbor Beta");
    assert_eq!(split.versions.len(), 1);
    assert_eq!(split.versions[0].id, merge_version);
    assert_eq!(search("Lantern"), vec![ids[0]]);
}

#[test]
fn bookmarks_add_edit_remove() {
    let kit = Kit::new();
    let source = add_source(&kit, "Marks");
    let ids = seed(&kit, source, &[Song::new("mark", "Marked Song").duration_ms(200_000)]);
    let engine = kit.engine();
    kit.rt.run_until_idle();

    let revision = || engine.slices().library.borrow().revision;
    let before = revision();
    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::AddBookmark {
            track: ids[0],
            start_ms: 1_000,
            end_ms: Some(2_000),
            label: "Chorus".into(),
            note: "part".into(),
        }),
    );
    let QueryResult::Bookmarks(list) = ask(&kit, &engine, Query::Bookmarks { track: Some(ids[0]) }) else {
        panic!("expected bookmarks");
    };
    assert_eq!(list.len(), 1);
    let bookmark = list[0].clone();
    assert_eq!(
        (bookmark.track, bookmark.start_ms, bookmark.end_ms),
        (ids[0], 1_000, Some(2_000))
    );
    assert_eq!((bookmark.label.as_str(), bookmark.note.as_str()), ("Chorus", "part"));
    assert_eq!(bookmark.created_at, kit.rt.unix_ms());
    assert_eq!(revision(), before + 1);

    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::EditBookmark {
            id: bookmark.id,
            label: "Chorus 2".into(),
            note: "new".into(),
        }),
    );
    let QueryResult::Bookmarks(list) = ask(&kit, &engine, Query::Bookmarks { track: None }) else {
        panic!("expected bookmarks");
    };
    assert_eq!(list[0].label, "Chorus 2");
    assert_eq!(list[0].note, "new");
    assert_eq!(revision(), before + 2);

    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::RemoveBookmark { id: bookmark.id }),
    );
    let QueryResult::Bookmarks(list) = ask(&kit, &engine, Query::Bookmarks { track: None }) else {
        panic!("expected bookmarks");
    };
    assert!(list.is_empty());

    dispatch(
        &kit,
        &engine,
        Intent::Library(LibraryIntent::RemoveBookmark { id: bookmark.id }),
    );
    let QueryResult::Bookmarks(list) = ask(&kit, &engine, Query::Bookmarks { track: None }) else {
        panic!("expected bookmarks");
    };
    assert!(list.is_empty(), "removing it again only gives a notice");
    assert_eq!(revision(), before + 3, "failed deletes do not refresh the list");
}

#[test]
fn today_is_local() {
    let kit = Kit::new();
    let source = add_source(&kit, "Clock");
    let ids = seed(
        &kit,
        source,
        &[
            Song::new("day-a", "Day A"),
            Song::new("day-b", "Day B"),
            Song::new("day-c", "Day C"),
        ],
    );
    let state = StateRepo::new(kit.db.clone());
    let week_play = START - 6 * DAY_MS - (5 * HOUR_MS + 20 * MINUTE_MS);
    let on_day_play = START - 365 * DAY_MS - (5 * HOUR_MS + 20 * MINUTE_MS);
    let other_day_play = START - 364 * DAY_MS - (5 * HOUR_MS + 20 * MINUTE_MS);
    let record = |track: TrackId, started_at: UnixMs| PlayRecord {
        track,
        source: Some(source),
        started_at,
        played_ms: 200_000,
        completed: true,
        device: "test".into(),
    };
    kit.rt.block_on(state.record_play(record(ids[0], week_play))).unwrap();
    kit.rt.block_on(state.record_play(record(ids[1], on_day_play))).unwrap();
    kit.rt
        .block_on(state.record_play(record(ids[2], other_day_play)))
        .unwrap();
    let engine = kit.engine();
    kit.rt.run_until_idle();

    let QueryResult::Stats(report) = ask(
        &kit,
        &engine,
        Query::Stats {
            range: StatsRange::Week,
        },
    ) else {
        panic!("expected stats");
    };
    assert_eq!(report.plays, 1);
    assert_eq!(report.listened_ms, 200_000);
    assert_eq!(report.by_day.len(), 1);
    assert_eq!(report.by_day[0].day, 20251226);
    assert_eq!(report.by_day[0].listened_ms, 200_000);
    assert_eq!(report.by_hour[0], 200_000);
    assert_eq!(report.by_hour[18], 0);

    let QueryResult::Recent(items) = ask(
        &kit,
        &engine,
        Query::Recent {
            what: RecentKind::OnThisDay,
            limit: 10,
        },
    ) else {
        panic!("expected recent items");
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].at, on_day_play);
    assert_eq!(items[0].track.as_ref().map(|track| track.id), Some(ids[1]));
}

#[test]
fn plays_are_recorded_from_events() {
    let kit = Kit::new();
    let source = add_source(&kit, "History");
    let ids = seed(
        &kit,
        source,
        &[
            Song::new("one", "One").duration_ms(200_000),
            Song::new("two", "Two").duration_ms(200_000),
        ],
    );
    let engine = kit.engine();
    kit.rt.run_until_idle();
    let repo = LibraryRepo::new(kit.db.clone());
    let first_version = kit.rt.block_on(repo.track(ids[0])).unwrap().versions[0].id;
    let second_version = kit.rt.block_on(repo.track(ids[1])).unwrap().versions[0].id;
    let before_revision = engine.slices().library.borrow().revision;
    let cx = engine.cx(Part::Playback);
    cx.emit(Event::PlayEnded {
        play: 1,
        track: ids[0],
        version: first_version,
        started_at: 1_000,
        heard_ms: 120_000,
        completed: true,
    });
    cx.emit(Event::PlayEnded {
        play: 2,
        track: ids[1],
        version: second_version,
        started_at: 2_000,
        heard_ms: 120_000,
        completed: false,
    });
    cx.emit(Event::PlayEnded {
        play: 3,
        track: TrackId(999_999),
        version: VersionId(999_999),
        started_at: 3_000,
        heard_ms: 1_000,
        completed: false,
    });
    kit.rt.run_until_idle();
    let state = StateRepo::new(kit.db.clone());
    let history = kit.rt.block_on(state.history(0, 10)).unwrap();
    assert_eq!(history.total, 2, "one row for every play of a song that exists");
    let newest = &history.items[0];
    assert_eq!(
        (newest.track, newest.started_at, newest.played_ms, newest.completed),
        (ids[1], 2_000, 120_000, false)
    );
    assert_eq!(newest.source, Some(source));
    assert_eq!(newest.device, "Test device");
    let older = &history.items[1];
    assert_eq!(
        (older.track, older.started_at, older.played_ms, older.completed),
        (ids[0], 1_000, 120_000, true)
    );
    assert!(
        engine.slices().library.borrow().revision >= before_revision + 2,
        "plays raise the revision"
    );
    let QueryResult::Tracks(page) = ask(&kit, &engine, Query::TracksByIds { ids: ids.clone() }) else {
        panic!("expected tracks");
    };
    assert_eq!(page.items[0].state.play_count, 1);
    assert_eq!(page.items[1].state.play_count, 1);
}
