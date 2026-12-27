//! Playlists: local edits that show at once, syncing with a server, and what a scan brings.
#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use au_contracts::engine::{
    AlbumFilter, AlbumSort, AlbumSortKey, EngineApi, Intent, Notice, NoticeLevel, PlayTarget, PlaylistIntent, Query,
    QueryResult, Spot, TrackFilter, TrackSort, TrackSortKey,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{PlaylistId, SourceId, TrackId};
use au_contracts::model::{AudioFormat, Codec, Playlist, ReplayGain, SyncState};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, PlaylistWrite, RemotePlaylist, RemoteTrack, ScanSink, SourceConfig,
    SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_engine::spine::{Event, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_library::matching::key_track;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn keys(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| String::from(*item)).collect()
}

fn remote(item: &str, title: &str) -> RemoteTrack {
    RemoteTrack {
        item: item.into(),
        title: title.into(),
        artists: vec!["Test Artist".into()],
        album: None,
        album_artist: Some("Test Artist".into()),
        disc_no: None,
        track_no: None,
        year: None,
        genres: vec!["Pop".into()],
        duration_ms: 200_000,
        format: AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: None,
        },
        size_bytes: Some(1_000),
        path: None,
        cover_key: None,
        mbid_recording: None,
        mbid_album: None,
        gain: ReplayGain::default(),
        liked: Some(false),
        rating: Some(0),
        play_count: Some(0),
        last_played_at: None,
        added_at: Some(1_000),
        modified_at: Some(1_000),
        compilation: Some(false),
    }
}

fn in_album(mut track: RemoteTrack, album: &str, track_no: u16) -> RemoteTrack {
    track.album = Some(album.into());
    track.album_artist = Some("Test Artist".into());
    track.disc_no = Some(1);
    track.track_no = Some(track_no);
    track.year = Some(2020);
    track.cover_key = Some(format!("cover-{album}"));
    track
}

fn at_path(mut track: RemoteTrack, path: &str) -> RemoteTrack {
    track.path = Some(path.into());
    track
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
        Self {
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            audio: FakeAudio::new(rt.clone()),
            rt,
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
}

fn add_source(kit: &Kit, name: &str) -> SourceId {
    add_kind(kit, name, SourceKind::Local)
}

fn add_kind(kit: &Kit, name: &str, kind: SourceKind) -> SourceId {
    let config = SourceConfig {
        id: SourceId(0),
        kind,
        name: name.into(),
        enabled: true,
        priority: 0,
        base_url: None,
        username: None,
        options: serde_json::json!({}),
    };
    kit.rt.block_on(SourceRepo::new(kit.db.clone()).add(config, 0)).unwrap()
}

fn seed(kit: &Kit, source: SourceId, tracks: &[RemoteTrack]) -> BTreeMap<String, TrackId> {
    let keyed = tracks.iter().map(|track| key_track(source, track, None)).collect();
    let library = LibraryRepo::new(kit.db.clone());
    kit.rt.block_on(library.upsert(source, keyed)).unwrap();
    let items: Vec<String> = tracks.iter().map(|track| track.item.clone()).collect();
    let ids = kit.rt.block_on(library.item_tracks(source, items)).unwrap();
    tracks.iter().map(|track| track.item.clone()).zip(ids).collect()
}

fn query(kit: &Kit, engine: &Engine, query: Query) -> QueryResult {
    kit.rt.block_on(engine.query(query)).unwrap()
}

fn playlists(kit: &Kit, engine: &Engine) -> Vec<Playlist> {
    match query(kit, engine, Query::Playlists) {
        QueryResult::Playlists(list) => list,
        _ => panic!("expected playlists"),
    }
}

fn named_playlist(kit: &Kit, engine: &Engine, name: &str) -> Playlist {
    playlists(kit, engine)
        .into_iter()
        .find(|playlist| playlist.name == name)
        .unwrap_or_else(|| panic!("no playlist named {name}"))
}

fn items(kit: &Kit, engine: &Engine, id: PlaylistId) -> Vec<TrackId> {
    match query(
        kit,
        engine,
        Query::PlaylistItems {
            id,
            offset: 0,
            limit: 500,
        },
    ) {
        QueryResult::Tracks(page) => page.items.into_iter().map(|track| track.id).collect(),
        _ => panic!("expected playlist items"),
    }
}

fn dispatch(kit: &Kit, engine: &Engine, intent: Intent) {
    engine.dispatch(intent);
    kit.rt.run_until_idle();
}

fn playlist_intent(kit: &Kit, engine: &Engine, intent: PlaylistIntent) {
    dispatch(kit, engine, Intent::Playlist(intent));
}

fn create_local(kit: &Kit, engine: &Engine, name: &str) -> PlaylistId {
    playlist_intent(
        kit,
        engine,
        PlaylistIntent::Create {
            name: name.into(),
            what: None,
            source: None,
        },
    );
    named_playlist(kit, engine, name).id
}

fn at_once<T>(mut future: BoxFut<'static, T>) -> Option<T> {
    match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

fn notices(engine: &Engine) -> Vec<Notice> {
    let next = || at_once(engine.next_notice());
    std::iter::from_fn(next).collect()
}

struct Server {
    source: SourceId,
    rt: Arc<FakeRuntime>,
    tracks: Vec<RemoteTrack>,
    state: Mutex<ServerState>,
}

struct ServerState {
    rows: BTreeMap<String, RemotePlaylist>,
    writes: Vec<PlaylistWrite>,
    online: bool,
    delay_ms: u64,
    revision: u64,
}

impl Server {
    fn new(source: SourceId, rt: Arc<FakeRuntime>, tracks: Vec<RemoteTrack>) -> Arc<Self> {
        Arc::new(Self {
            source,
            rt,
            tracks,
            state: Mutex::new(ServerState {
                rows: BTreeMap::new(),
                writes: Vec::new(),
                online: true,
                delay_ms: 0,
                revision: 0,
            }),
        })
    }

    fn add_playlist(&self, key: &str, name: &str, items: &[&str], writable: bool) -> RemotePlaylist {
        let mut state = lock(&self.state);
        state.revision += 1;
        let row = RemotePlaylist {
            key: key.into(),
            name: name.into(),
            items: keys(items),
            revision: Some(state.revision.to_string()),
            writable,
        };
        state.rows.insert(row.key.clone(), row.clone());
        row
    }

    fn set_items(&self, key: &str, items: &[&str]) {
        let mut state = lock(&self.state);
        let next = state.revision + 1;
        state.revision = next;
        let row = state.rows.get_mut(key).expect("the playlist exists");
        row.items = keys(items);
        row.revision = Some(next.to_string());
    }

    fn row(&self, key: &str) -> Option<RemotePlaylist> {
        lock(&self.state).rows.get(key).cloned()
    }

    fn writes(&self) -> Vec<PlaylistWrite> {
        lock(&self.state).writes.clone()
    }

    fn set_delay(&self, ms: u64) {
        lock(&self.state).delay_ms = ms;
    }

    fn set_online(&self, online: bool) {
        lock(&self.state).online = online;
    }

    async fn ready(&self) -> Result<(), CoreError> {
        let delay = lock(&self.state).delay_ms;
        if delay > 0 {
            self.rt.sleep_ms(delay).await;
        }
        if !lock(&self.state).online {
            return Err(CoreError::new(ErrorCode::Offline, "server offline"));
        }
        Ok(())
    }
}

fn missing() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "no such playlist")
}

fn stale() -> CoreError {
    CoreError::new(ErrorCode::Conflict, "stale playlist revision")
}

impl MediaProvider for Server {
    fn source(&self) -> SourceId {
        self.source
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Subsonic
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
            | Capabilities::PLAYLISTS_READ
            | Capabilities::PLAYLISTS_WRITE
            | Capabilities::LIVE_SEARCH
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async move {
            Ok(Health {
                latency_ms: 0,
                server_name: "Test server".into(),
                server_version: None,
                capabilities: self.capabilities(),
                warning: None,
            })
        })
    }

    fn scan<'a>(&'a self, _: Option<SyncCursor>, _: &'a mut dyn ScanSink) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not used")) })
    }

    fn resolve<'a>(&'a self, _: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not used")) })
    }

    fn search<'a>(&'a self, query: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>> {
        Box::pin(async move {
            self.ready().await?;
            let query = query.to_lowercase();
            let limit = usize::try_from(limit).unwrap_or(usize::MAX);
            Ok(self
                .tracks
                .iter()
                .filter(|track| track.title.to_lowercase().contains(&query))
                .take(limit)
                .cloned()
                .collect())
        })
    }

    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>> {
        Box::pin(async move {
            self.ready().await?;
            Ok(lock(&self.state).rows.values().cloned().collect())
        })
    }

    fn write_playlist<'a>(&'a self, op: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
        Box::pin(async move {
            self.ready().await?;
            let mut state = lock(&self.state);
            state.writes.push(op.clone());
            match op {
                PlaylistWrite::Create { name, items } => {
                    let next = state.revision + 1;
                    state.revision = next;
                    let row = RemotePlaylist {
                        key: format!("created-{next}"),
                        name: name.clone(),
                        items: items.clone(),
                        revision: Some(next.to_string()),
                        writable: true,
                    };
                    state.rows.insert(row.key.clone(), row.clone());
                    Ok(row)
                }
                PlaylistWrite::Replace { key, items, base } => {
                    let next = state.revision + 1;
                    let row = state.rows.get_mut(key).ok_or_else(missing)?;
                    if base != &row.revision {
                        return Err(stale());
                    }
                    row.items = items.clone();
                    row.revision = Some(next.to_string());
                    let done = row.clone();
                    state.revision = next;
                    Ok(done)
                }
                PlaylistWrite::Rename { key, name, base } => {
                    let next = state.revision + 1;
                    let row = state.rows.get_mut(key).ok_or_else(missing)?;
                    if base != &row.revision {
                        return Err(stale());
                    }
                    row.name.clone_from(name);
                    row.revision = Some(next.to_string());
                    let done = row.clone();
                    state.revision = next;
                    Ok(done)
                }
                PlaylistWrite::Delete { key, base } => {
                    let row = state.rows.get(key).ok_or_else(missing)?.clone();
                    if base != &row.revision {
                        return Err(stale());
                    }
                    state.rows.remove(key);
                    let next = state.revision + 1;
                    state.revision = next;
                    Ok(row)
                }
                _ => Err(CoreError::new(ErrorCode::Unsupported, "unexpected playlist write")),
            }
        })
    }
}

struct Conflict {
    kit: Kit,
    server: Arc<Server>,
    engine: Engine,
    playlist: PlaylistId,
    ids: BTreeMap<String, TrackId>,
}

fn conflict_fixture() -> Conflict {
    let kit = Kit::new();
    let source = add_source(&kit, "Server");
    let songs = vec![remote("a", "Alpha"), remote("b", "Beta"), remote("c", "Gamma")];
    let ids = seed(&kit, source, &songs);
    let server = Server::new(source, kit.rt.clone(), songs);
    server.add_playlist("list", "Server list", &["a", "b", "c"], true);
    let engine = kit.engine();
    engine.cx(Part::Playlists).providers.put(server.clone());
    kit.rt.run_until_idle();
    engine.cx(Part::Playlists).emit(Event::ScanFinished { source });
    kit.rt.run_until_idle();

    let playlist = named_playlist(&kit, &engine, "Server list");
    assert_eq!(playlist.source, Some(source));
    assert_eq!(playlist.sync, SyncState::Synced);
    assert_eq!(items(&kit, &engine, playlist.id), vec![ids["a"], ids["b"], ids["c"]]);

    // Edit locally while the server cannot be reached, so the change waits.
    server.set_online(false);
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Move {
            id: playlist.id,
            from: Spot {
                index: 0,
                track: ids["a"],
            },
            to: 1,
        },
    );
    assert_eq!(items(&kit, &engine, playlist.id), vec![ids["b"], ids["a"], ids["c"]]);
    assert_eq!(named_playlist(&kit, &engine, "Server list").sync, SyncState::Pending);
    assert!(server.writes().is_empty());

    // Meanwhile another device puts the playlist in another order.
    server.set_online(true);
    server.set_items("list", &["c", "a", "b"]);
    engine.cx(Part::Playlists).emit(Event::ScanFinished { source });
    kit.rt.run_until_idle();
    assert_eq!(named_playlist(&kit, &engine, "Server list").sync, SyncState::Conflict);
    assert!(server.writes().is_empty(), "a conflict changes nothing on the server");

    Conflict {
        kit,
        server,
        engine,
        playlist: playlist.id,
        ids,
    }
}

#[test]
fn deleting_a_cross_server_mix_leaves_the_original_server_list_intact() {
    let kit = Kit::new();
    let source = add_kind(&kit, "North", SourceKind::Subsonic);
    let other = add_kind(&kit, "South", SourceKind::Jellyfin);
    let songs = vec![remote("a", "Alpha")];
    seed(&kit, source, &songs);
    let more = seed(&kit, other, &[remote("b", "Beta")]);
    let server = Server::new(source, kit.rt.clone(), songs);
    server.add_playlist("list", "Server list", &["a"], true);
    let engine = kit.engine();
    engine.cx(Part::Playlists).providers.put(server.clone());
    kit.rt.run_until_idle();
    engine.cx(Part::Playlists).emit(Event::ScanFinished { source });
    kit.rt.run_until_idle();
    let id = named_playlist(&kit, &engine, "Server list").id;
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id,
            what: PlayTarget::Tracks(vec![more["b"]]),
        },
    );
    assert_eq!(items(&kit, &engine, id).len(), 2);
    playlist_intent(&kit, &engine, PlaylistIntent::Delete { id });
    assert!(playlists(&kit, &engine).iter().all(|p| p.id != id));
    assert_eq!(server.row("list").unwrap().items, keys(&["a"]));
    assert!(server.writes().is_empty());
}

#[test]
fn edit_shows_at_once_and_syncs_later() {
    let kit = Kit::new();
    let source = add_source(&kit, "Server");
    let songs = vec![remote("a", "Alpha"), remote("b", "Beta"), remote("c", "Gamma")];
    let ids = seed(&kit, source, &songs);
    let server = Server::new(source, kit.rt.clone(), songs);
    server.add_playlist("list", "Server list", &["a", "b"], true);
    let engine = kit.engine();
    engine.cx(Part::Playlists).providers.put(server.clone());
    kit.rt.run_until_idle();
    engine.cx(Part::Playlists).emit(Event::ScanFinished { source });
    kit.rt.run_until_idle();

    let list = named_playlist(&kit, &engine, "Server list");
    assert_eq!(list.sync, SyncState::Synced);
    assert_eq!(items(&kit, &engine, list.id), vec![ids["a"], ids["b"]]);

    server.set_delay(1_000);
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id: list.id,
            what: PlayTarget::Tracks(vec![ids["c"]]),
        },
    );

    // The local edit is visible at once.
    assert_eq!(items(&kit, &engine, list.id), vec![ids["a"], ids["b"], ids["c"]]);
    assert!(server.writes().is_empty(), "the server has not been asked yet");
    assert_eq!(server.row("list").unwrap().items, keys(&["a", "b"]));

    // It reaches the server once the server answers, and the screens hear that nothing waits any more.
    let revision = || engine.slices().library.borrow().revision;
    let shown = revision();
    kit.rt.advance_ms(5_000);
    assert!(revision() > shown);
    assert_eq!(server.row("list").unwrap().items, keys(&["a", "b", "c"]));
    let writes = server.writes();
    assert_eq!(writes.len(), 1);
    assert!(matches!(&writes[0], PlaylistWrite::Replace { key, .. } if key == "list"));
    assert_eq!(named_playlist(&kit, &engine, "Server list").sync, SyncState::Synced);

    // Looking for waiting changes from time to time makes no screen read its list again.
    let shown = revision();
    kit.rt.advance_ms(120_000);
    assert_eq!(revision(), shown);
}

#[test]
fn playlist_sources_only_include_distinct_matching_recordings() {
    let kit = Kit::new();
    let a = add_source(&kit, "First");
    let b = add_source(&kit, "Second");
    let first = seed(&kit, a, &[remote("one", "Alpha"), remote("two", "Beta")]);
    let second = seed(&kit, b, &[remote("three", "Gamma")]);
    let engine = kit.engine();
    kit.rt.run_until_idle();
    let id = create_local(&kit, &engine, "Mixed");
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id,
            what: PlayTarget::Tracks(vec![first["one"], second["three"], first["two"]]),
        },
    );
    assert_eq!(
        query(&kit, &engine, Query::PlaylistSources),
        QueryResult::PlaylistSources(vec![(id, vec![a, b])])
    );
    // Preserve the visible recording (as with a missing file in a kept playlist).
    // The remaining source alone must not make the entire list look shareable.
    kit.rt
        .block_on(kit.db.write("test.missing", move |tx| {
            tx.execute("UPDATE track_versions SET missing_since=1 WHERE source_id=?1", [b.0])?;
            Ok(())
        }))
        .unwrap();
    assert_eq!(named_playlist(&kit, &engine, "Mixed").track_count, 3);
    assert_eq!(
        query(&kit, &engine, Query::PlaylistSources),
        QueryResult::PlaylistSources(vec![])
    );
}

#[test]
fn add_takes_any_target() {
    let kit = Kit::new();
    let local = add_source(&kit, "Files");
    let songs = vec![
        in_album(at_path(remote("one", "Alpha"), "Set/01.flac"), "Record One", 1),
        in_album(at_path(remote("two", "Beta"), "Set/02.flac"), "Record One", 2),
        in_album(at_path(remote("three", "Gamma"), "Other/01.flac"), "Record Two", 1),
    ];
    let ids = seed(&kit, local, &songs);

    let live_source = add_source(&kit, "Live");
    let server = Server::new(
        live_source,
        kit.rt.clone(),
        vec![remote("live-1", "Live Alpha"), remote("live-2", "Live Beta")],
    );
    let engine = kit.engine();
    engine.cx(Part::Playlists).providers.put(server.clone());
    kit.rt.run_until_idle();

    let QueryResult::Albums(albums) = query(
        &kit,
        &engine,
        Query::Albums {
            filter: AlbumFilter::All,
            sort: AlbumSort {
                by: AlbumSortKey::Title,
                descending: false,
            },
            offset: 0,
            limit: 100,
        },
    ) else {
        panic!("expected albums");
    };
    let album = albums
        .items
        .iter()
        .find(|album| album.title == "Record One")
        .unwrap()
        .id;
    let album_playlist = create_local(&kit, &engine, "From album");
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id: album_playlist,
            what: PlayTarget::Album(album),
        },
    );
    assert_eq!(items(&kit, &engine, album_playlist), vec![ids["one"], ids["two"]]);

    let folder_playlist = create_local(&kit, &engine, "From folder");
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id: folder_playlist,
            what: PlayTarget::Folder {
                source: local,
                path: "Set".into(),
            },
        },
    );
    assert_eq!(items(&kit, &engine, folder_playlist), vec![ids["one"], ids["two"]]);

    let sort = TrackSort {
        by: TrackSortKey::Title,
        descending: true,
    };
    let expected: Vec<TrackId> = match query(
        &kit,
        &engine,
        Query::Tracks {
            filter: TrackFilter::All,
            sort,
            offset: 0,
            limit: 500,
        },
    ) {
        QueryResult::Tracks(page) => page.items.into_iter().map(|track| track.id).collect(),
        _ => panic!("expected tracks"),
    };
    let list_playlist = create_local(&kit, &engine, "From list");
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id: list_playlist,
            what: PlayTarget::List {
                filter: TrackFilter::All,
                sort,
            },
        },
    );
    assert_eq!(items(&kit, &engine, list_playlist), expected);

    let found = kit.rt.block_on(MediaProvider::search(&*server, "Live", 10)).unwrap();
    assert_eq!(found.len(), 2);
    let live_playlist = create_local(&kit, &engine, "From search");
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id: live_playlist,
            what: PlayTarget::Remote {
                source: live_source,
                items: found,
            },
        },
    );
    let added = items(&kit, &engine, live_playlist);
    assert_eq!(added.len(), 2);
    let QueryResult::Tracks(stored) = query(&kit, &engine, Query::TracksByIds { ids: added }) else {
        panic!("expected tracks");
    };
    let titles: Vec<&str> = stored.items.iter().map(|track| track.title.as_str()).collect();
    assert_eq!(titles, vec!["Live Alpha", "Live Beta"]);
}

#[test]
fn add_duplicate_asks() {
    let kit = Kit::new();
    let local = add_source(&kit, "Files");
    let songs = vec![remote("one", "Alpha"), remote("two", "Beta")];
    let ids = seed(&kit, local, &songs);
    let engine = kit.engine();
    kit.rt.run_until_idle();

    let playlist = create_local(&kit, &engine, "Keep");
    let what = PlayTarget::Tracks(vec![ids["one"]]);
    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id: playlist,
            what: what.clone(),
        },
    );
    assert_eq!(items(&kit, &engine, playlist), vec![ids["one"]]);

    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Add {
            id: playlist,
            what: what.clone(),
        },
    );
    assert_eq!(
        items(&kit, &engine, playlist),
        vec![ids["one"]],
        "nothing was added twice"
    );
    let told = notices(&engine);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].level, NoticeLevel::Info);
    assert_eq!(told[0].key, "playlists.duplicate");
    let action = told[0].action.clone().expect("the notice offers to add anyway");
    assert_eq!(action, Intent::Playlist(PlaylistIntent::Add { id: playlist, what }));

    dispatch(&kit, &engine, action);
    assert_eq!(items(&kit, &engine, playlist), vec![ids["one"], ids["one"]]);
    assert!(notices(&engine).is_empty());
}

#[test]
fn conflict_choice() {
    for keep_mine in [true, false] {
        let f = conflict_fixture();
        let intent = if keep_mine {
            PlaylistIntent::KeepMine { id: f.playlist }
        } else {
            PlaylistIntent::TakeTheirs { id: f.playlist }
        };
        playlist_intent(&f.kit, &f.engine, intent);

        let list = named_playlist(&f.kit, &f.engine, "Server list");
        assert_eq!(list.sync, SyncState::Synced, "KeepMine={keep_mine}");
        let expected = if keep_mine {
            vec![f.ids["b"], f.ids["a"], f.ids["c"]]
        } else {
            vec![f.ids["c"], f.ids["a"], f.ids["b"]]
        };
        assert_eq!(items(&f.kit, &f.engine, f.playlist), expected);
        let remote_items = f.server.row("list").unwrap().items;
        let remote_ids: Vec<TrackId> = remote_items.iter().map(|item| f.ids[item.as_str()]).collect();
        assert_eq!(remote_ids, expected);
    }
}

#[test]
fn scan_brings_new_server_playlists() {
    let kit = Kit::new();
    let source = add_source(&kit, "Server");
    let songs = vec![remote("a", "Alpha"), remote("b", "Beta"), remote("c", "Gamma")];
    let ids = seed(&kit, source, &songs);
    let server = Server::new(source, kit.rt.clone(), songs);
    server.add_playlist("first", "First list", &["a", "b"], true);
    let engine = kit.engine();
    engine.cx(Part::Playlists).providers.put(server.clone());
    kit.rt.run_until_idle();

    engine.cx(Part::Playlists).emit(Event::ScanFinished { source });
    kit.rt.run_until_idle();
    let first = named_playlist(&kit, &engine, "First list");
    assert_eq!(first.source, Some(source));
    assert_eq!(first.sync, SyncState::Synced);
    assert_eq!(items(&kit, &engine, first.id), vec![ids["a"], ids["b"]]);

    server.add_playlist("second", "Second list", &["b", "c"], true);
    engine.cx(Part::Playlists).emit(Event::ScanFinished { source });
    kit.rt.run_until_idle();
    let second = named_playlist(&kit, &engine, "Second list");
    assert_eq!(second.source, Some(source));
    assert_eq!(second.sync, SyncState::Synced);
    assert_eq!(items(&kit, &engine, second.id), vec![ids["b"], ids["c"]]);
    assert_eq!(playlists(&kit, &engine).len(), 2);
    assert!(server.writes().is_empty(), "a pull writes nothing");
}

#[test]
fn read_only_playlist_is_copied() {
    let kit = Kit::new();
    let source = add_source(&kit, "Server");
    let songs = vec![remote("a", "Alpha"), remote("b", "Beta")];
    let ids = seed(&kit, source, &songs);
    let server = Server::new(source, kit.rt.clone(), songs);
    server.add_playlist("list", "Server list", &["a", "b"], false);
    let engine = kit.engine();
    engine.cx(Part::Playlists).providers.put(server.clone());
    kit.rt.run_until_idle();
    engine.cx(Part::Playlists).emit(Event::ScanFinished { source });
    kit.rt.run_until_idle();

    let original = named_playlist(&kit, &engine, "Server list");
    assert_eq!(original.source, Some(source));

    playlist_intent(
        &kit,
        &engine,
        PlaylistIntent::Rename {
            id: original.id,
            name: "My copy".into(),
        },
    );

    let lists = playlists(&kit, &engine);
    assert_eq!(lists.len(), 2, "the server playlist stays and a local copy is made");
    let kept = lists.iter().find(|playlist| playlist.id == original.id).unwrap();
    assert_eq!(kept.name, "Server list");
    assert_eq!(kept.source, Some(source));
    assert_eq!(kept.sync, SyncState::Synced);
    assert_eq!(items(&kit, &engine, kept.id), vec![ids["a"], ids["b"]]);

    let copy = lists.iter().find(|playlist| playlist.id != original.id).unwrap();
    assert_eq!(copy.name, "My copy");
    assert_eq!(copy.source, None);
    assert_eq!(copy.sync, SyncState::LocalOnly);
    assert_eq!(items(&kit, &engine, copy.id), vec![ids["a"], ids["b"]]);

    assert!(server.writes().is_empty(), "the server was not asked to change");
    assert_eq!(server.row("list").unwrap().name, "Server list");
    assert_eq!(server.row("list").unwrap().items, keys(&["a", "b"]));
    assert!(
        notices(&engine)
            .iter()
            .any(|notice| notice.key.as_str() == "playlists.copied")
    );
}
