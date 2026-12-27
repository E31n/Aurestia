//! Three-way playlist edits, with a real store and simulated server races.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::engine::{TrackFilter, TrackSort};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{PlaylistId, SourceId, TrackId};
use au_contracts::model::SyncState;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, PlaylistWrite, RemotePlaylist, ScanSink, SourceConfig, SourceKind,
    StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::BoxFut;
use au_library::matching::key_track;
use au_library::playlist_sync::{Choice, PlaylistSync, merge};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::outbox::{DROP_AFTER_MS, OutboxRepo};
use au_store::playlists::{NewPlaylist, PlaylistRepo};
use au_store::sources::SourceRepo;
use au_testkit::{FakeProvider, FakeProviders, FakeRuntime, START, library};
use fastrand::Rng;

#[test]
fn both_added() {
    let result = merge(b"ABC", b"ABCX", b"ABCY");
    assert_eq!(result.items, b"ABCXY");
    assert!(result.conflicts.is_empty());
    assert_eq!(merge(b"AA", b"AAA", b"AAX").items, b"AAAX");
}

#[test]
fn removed_here_moved_there() {
    assert_eq!(merge(b"ABC", b"AC", b"BAC").items, b"AC");
    assert_eq!(merge(b"ABA", b"AB", b"AAB").items, b"AB");
}

#[test]
fn reorder_wins_over_append() {
    assert_eq!(merge(b"ABC", b"CAB", b"ABCX").items, b"CABX");
    assert_eq!(merge(b"ABC", b"ABCX", b"CAB").items, b"CABX");
    assert!(!merge(b"ABC", b"CAB", b"BAC").conflicts.is_empty());
}

#[test]
fn merge_preserves_every_surviving_occurrence() {
    let mut rng = Rng::with_seed(0x0012_2026);
    for _ in 0..3_000 {
        let mut list = || (0..rng.usize(..32)).map(|_| rng.usize(..8)).collect::<Vec<_>>();
        let (base, mine, theirs) = (list(), list(), list());
        let result = merge(&base, &mine, &theirs);
        for key in 0..8 {
            let count = |list: &[usize]| list.iter().filter(|&&item| item == key).count();
            let (b, m, t) = (count(&base), count(&mine), count(&theirs));
            // A base occurrence survives if neither removed it. Equal additions agree.
            assert_eq!(count(&result.items), b.min(m).min(t) + m.max(t).saturating_sub(b));
        }
        let same = merge(&base, &mine, &mine);
        assert!(same.conflicts.is_empty());
        assert_eq!(same.items, mine);
        let again = merge(&result.items, &result.items, &result.items);
        assert_eq!(again.items, result.items);
        assert!(again.conflicts.is_empty());
    }
}

fn keys(s: &str) -> Vec<String> {
    s.chars().map(|c| c.to_string()).collect()
}

fn remote(items: &str) -> RemotePlaylist {
    RemotePlaylist {
        key: "list".into(),
        name: "Songs".into(),
        items: keys(items),
        revision: Some("1".into()),
        writable: true,
    }
}

// FakeProvider supplies the songs, capabilities and failures. Its playlist methods
// only return Unsupported, so add a mutable playlist and conditional writes here.
struct Server {
    fake: FakeProvider,
    row: Mutex<Option<RemotePlaylist>>,
    writes: Mutex<Vec<PlaylistWrite>>,
    race: Mutex<Option<RemotePlaylist>>,
    during_write: Mutex<Option<(PlaylistRepo, PlaylistId, TrackId)>>,
    during_pull: Mutex<Option<(PlaylistRepo, PlaylistId, TrackId)>>,
}

impl MediaProvider for Server {
    fn source(&self) -> SourceId {
        self.fake.source()
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Subsonic
    }

    fn capabilities(&self) -> Capabilities {
        MediaProvider::capabilities(&self.fake)
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        self.fake.health()
    }

    fn scan<'a>(
        &'a self,
        cursor: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        self.fake.scan(cursor, sink)
    }

    fn resolve<'a>(&'a self, item: &'a str, req: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        self.fake.resolve(item, req)
    }

    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>> {
        Box::pin(async move {
            self.health().await?;
            let snapshot = self.row.lock().unwrap().iter().cloned().collect();
            let edit = self.during_pull.lock().unwrap().take();
            if let Some((repo, id, track)) = edit {
                repo.insert_at(id, u32::MAX, track, START).await?;
            }
            Ok(snapshot)
        })
    }

    fn write_playlist<'a>(&'a self, op: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
        Box::pin(async move {
            self.health().await?;
            self.writes.lock().unwrap().push(op.clone());
            let edit = self.during_write.lock().unwrap().take();
            if let Some((repo, id, track)) = edit {
                repo.insert_at(id, u32::MAX, track, START).await?;
            }
            let mut row = self.row.lock().unwrap();
            if let Some(other) = self.race.lock().unwrap().take() {
                *row = Some(other);
            }
            if let PlaylistWrite::Create { name, items } = op {
                assert!(row.is_none());
                let mut created = remote("");
                created.name.clone_from(name);
                created.items.clone_from(items);
                *row = Some(created.clone());
                return Ok(created);
            }
            let current = row.as_mut().expect("existing playlist");
            let (PlaylistWrite::Replace { key, base, .. } | PlaylistWrite::Rename { key, base, .. }) = op else {
                panic!("unexpected operation {op:?}");
            };
            assert_eq!(key, &current.key);
            if base != &current.revision {
                return Err(CoreError::new(ErrorCode::Conflict, "stale revision"));
            }
            match op {
                PlaylistWrite::Replace { items, .. } => current.items.clone_from(items),
                PlaylistWrite::Rename { name, .. } => current.name.clone_from(name),
                _ => unreachable!(),
            }
            current.revision = current.revision.as_ref().map(|rev| format!("{rev}+"));
            Ok(current.clone())
        })
    }
}

struct Fixture {
    db: Db,
    sync: PlaylistSync,
    server: Arc<Server>,
    repo: PlaylistRepo,
    rt: Arc<FakeRuntime>,
    outbox: OutboxRepo,
    id: PlaylistId,
    tracks: BTreeMap<String, TrackId>,
}

async fn source(db: &Db, kind: SourceKind) -> SourceId {
    let config = SourceConfig {
        id: SourceId(0),
        name: "Test".into(),
        kind,
        enabled: true,
        priority: 0,
        base_url: None,
        username: None,
        options: Default::default(),
    };
    SourceRepo::new(db.clone()).add(config, START).await.unwrap()
}

impl Fixture {
    async fn new() -> Self {
        let rt = FakeRuntime::new();
        let db = Db::open(
            DbConfig {
                location: DbLocation::Memory,
                readers: 1,
            },
            rt.clone(),
        )
        .await
        .unwrap();
        let src = source(&db, SourceKind::Subsonic).await;
        let local = source(&db, SourceKind::Local).await;
        let mut songs = library(12, 6);
        for (song, key) in songs.iter_mut().zip(keys("ABCXYL")) {
            song.title = format!("Song {key}");
            song.item = key;
        }
        let lib = LibraryRepo::new(db.clone());
        lib.upsert(local, vec![key_track(local, &songs.pop().unwrap(), None)])
            .await
            .unwrap();
        let fake = FakeProvider::with(songs)
            .id(src)
            .capabilities(Capabilities::PLAYLISTS_READ | Capabilities::PLAYLISTS_WRITE);
        lib.upsert(src, fake.tracks().iter().map(|t| key_track(src, t, None)).collect())
            .await
            .unwrap();
        let page = lib.tracks(TrackFilter::All, TrackSort::default(), 0, 50).await.unwrap();
        let tracks = page
            .items
            .into_iter()
            .map(|t| (t.versions[0].item.clone(), t.id))
            .collect();
        let server = Arc::new(Server {
            fake,
            row: Mutex::new(Some(remote("ABC"))),
            writes: Mutex::default(),
            race: Mutex::default(),
            during_write: Mutex::default(),
            during_pull: Mutex::default(),
        });
        let providers = Arc::new(FakeProviders::new(vec![server.clone()]));
        let sync = PlaylistSync::new(db.clone(), providers, rt.clone());
        let repo = PlaylistRepo::new(db.clone());
        sync.pull(src).await.unwrap();
        let id = repo.find_by_remote(src, "list").await.unwrap().unwrap();
        let this = Self {
            sync,
            server,
            repo,
            rt,
            outbox: OutboxRepo::new(db.clone()),
            db,
            id,
            tracks,
        };
        this.assert_items("ABC").await;
        this
    }

    async fn append(&self, key: &str) {
        self.repo
            .insert_at(self.id, u32::MAX, self.tracks[key], START)
            .await
            .unwrap();
    }

    async fn assert_items(&self, expected: &str) {
        let rows = self.repo.all_items(self.id).await.unwrap();
        let ids: Vec<_> = rows.iter().map(|item| item.track).collect();
        assert_eq!(ids, keys(expected).iter().map(|k| self.tracks[k]).collect::<Vec<_>>());
    }

    fn remote(&self) -> RemotePlaylist {
        self.server.row.lock().unwrap().clone().unwrap()
    }

    async fn state(&self) -> SyncState {
        self.repo
            .list()
            .await
            .unwrap()
            .into_iter()
            .find(|p| p.id == self.id)
            .unwrap()
            .sync
    }
}

#[tokio::test]
async fn deleted_remotely_edited_here() {
    for choice in [Choice::KeepMine, Choice::TakeTheirs] {
        let f = Fixture::new().await;
        f.append("X").await;
        *f.server.row.lock().unwrap() = None;
        f.sync.pull(f.server.source()).await.unwrap();
        assert_eq!(f.state().await, SyncState::Conflict);
        f.assert_items("ABCX").await;
        assert!(f.server.writes.lock().unwrap().is_empty());
        assert!(f.server.row.lock().unwrap().is_none());
        f.sync.resolve(f.id, choice).await.unwrap();
        match choice {
            Choice::KeepMine => {
                assert_eq!(f.remote().items, keys("ABCX"));
                assert_eq!(f.state().await, SyncState::Synced);
            }
            Choice::TakeTheirs => {
                assert!(f.repo.list().await.unwrap().is_empty());
                assert!(f.server.row.lock().unwrap().is_none());
            }
        }
    }
}

#[tokio::test]
async fn mixed_servers_do_not_push_partial_edits_or_pull_over_local_songs() {
    let f = Fixture::new().await;
    let other = source(&f.db, SourceKind::Jellyfin).await;
    let mut song = library(91, 1).pop().unwrap();
    song.title = "Second server".into();
    let library = LibraryRepo::new(f.db.clone());
    library
        .upsert(other, vec![key_track(other, &song, None)])
        .await
        .unwrap();
    let foreign = library.item_tracks(other, vec![song.item]).await.unwrap()[0];
    f.append("X").await;
    f.append("L").await;
    f.repo.insert_at(f.id, 1, foreign, START).await.unwrap();
    let entries = f.repo.all_items(f.id).await.unwrap();
    f.sync.push(f.id).await.unwrap();
    f.sync.pull(f.server.source()).await.unwrap();
    assert_eq!(f.state().await, SyncState::LocalOnly);
    assert_eq!(f.repo.all_items(f.id).await.unwrap(), entries);
    assert_eq!(f.remote().items, keys("ABC"));
    assert!(f.server.writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn mixed_sources() {
    let f = Fixture::new().await;
    f.repo.insert_at(f.id, 1, f.tracks["L"], START).await.unwrap();
    f.append("A").await;
    let report = f.sync.push(f.id).await.unwrap();
    assert_eq!(report.local_only[&f.id], [f.tracks["L"]]);
    assert_eq!(f.remote().items, keys("ABCA"));
    f.sync.pull(f.server.source()).await.unwrap();
    f.assert_items("ALBCA").await;
    assert_eq!(f.server.writes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn lost_update_is_retried() {
    let f = Fixture::new().await;
    f.append("X").await;
    *f.server.race.lock().unwrap() = Some(RemotePlaylist {
        revision: Some("2".into()),
        ..remote("ABCY")
    });
    f.sync.push(f.id).await.unwrap();
    f.assert_items("ABCXY").await;
    assert_eq!(f.remote().items, keys("ABCXY"));
    assert_eq!(f.repo.sync_info(f.id).await.unwrap().remote_rev, f.remote().revision);
    let writes = f.server.writes.lock().unwrap();
    assert_eq!(writes.len(), 2);
    for (write, rev) in writes.iter().zip(["1", "2"]) {
        assert!(matches!(write, PlaylistWrite::Replace { base: Some(base), .. } if base == rev));
    }
}

#[tokio::test]
async fn without_revisions_compare_before_replacing() {
    let f = Fixture::new().await;
    f.server.row.lock().unwrap().as_mut().unwrap().revision = None;
    f.sync.pull(f.server.source()).await.unwrap();
    f.append("X").await;
    f.server.row.lock().unwrap().as_mut().unwrap().items = keys("BAC");
    f.sync.push(f.id).await.unwrap();
    assert_eq!(f.remote().items, keys("BACX"));
    f.assert_items("BACX").await;
}

#[tokio::test]
async fn edit_during_write_survives_the_answer() {
    let f = Fixture::new().await;
    f.append("X").await;
    *f.server.during_write.lock().unwrap() = Some((f.repo.clone(), f.id, f.tracks["Y"]));
    f.sync.push(f.id).await.unwrap();
    f.assert_items("ABCXY").await;
    assert_eq!(f.remote().items, keys("ABCXY"));
    assert_eq!(f.state().await, SyncState::Synced);
}

#[tokio::test]
async fn retry_only_our_lane_and_report_expiry() {
    let f = Fixture::new().await;
    f.outbox.push("other", None, None, &1, START).await.unwrap();
    f.append("X").await;
    f.server.fake.go_offline(true);
    assert_eq!(f.sync.push(f.id).await.unwrap().failed.len(), 1);
    assert_eq!(f.state().await, SyncState::Pending);
    f.server.fake.go_offline(false);
    f.rt.advance_ms(4_999);
    f.sync.flush().await.unwrap();
    assert_eq!(f.remote().items, keys("ABC"));
    f.rt.advance_ms(1);
    f.sync.flush().await.unwrap();
    assert_eq!(f.remote().items, keys("ABCX"));
    f.append("Y").await;
    f.server.fake.go_offline(true);
    f.sync.push(f.id).await.unwrap();
    f.rt.advance_ms(DROP_AFTER_MS as u64);
    assert_eq!(f.sync.flush().await.unwrap().dropped.len(), 1);
    assert_eq!(f.outbox.due("other", i64::MAX, 10).await.unwrap().len(), 1);
    f.assert_items("ABCXY").await;
}

#[tokio::test]
async fn create_then_rename_and_replace() {
    let f = Fixture::new().await;
    *f.server.row.lock().unwrap() = None;
    f.sync.pull(f.server.source()).await.unwrap();
    assert!(f.repo.list().await.unwrap().is_empty());
    let mut new = NewPlaylist::manual("First");
    new.source = Some(f.server.source());
    let id = f.repo.create(new, START).await.unwrap();
    f.sync.push(id).await.unwrap();
    assert_eq!(f.remote().name, "First");
    f.repo.rename(id, "Second", START).await.unwrap();
    f.repo.insert_at(id, 0, f.tracks["X"], START).await.unwrap();
    f.sync.push(id).await.unwrap();
    assert_eq!(f.remote().name, "Second");
    assert_eq!(f.remote().items, keys("X"));
}

#[tokio::test]
async fn edit_during_pull_uses_current_items_even_at_the_same_time() {
    let f = Fixture::new().await;
    *f.server.row.lock().unwrap() = Some(remote("ABCY"));
    *f.server.during_pull.lock().unwrap() = Some((f.repo.clone(), f.id, f.tracks["X"]));
    f.sync.pull(f.server.source()).await.unwrap();
    f.assert_items("ABCXY").await;
    assert_eq!(f.remote().items, keys("ABCXY"));
}

#[tokio::test]
async fn unknown_server_keys_are_never_sent_as_removals() {
    let f = Fixture::new().await;
    f.append("X").await;
    let mut info = f.repo.sync_info(f.id).await.unwrap();
    let row = remote("ABCZ");
    info.base_json = Some(serde_json::to_string(&row).unwrap());
    f.repo.set_sync_info(f.id, info, START).await.unwrap();
    *f.server.row.lock().unwrap() = Some(row);
    let report = f.sync.push(f.id).await.unwrap();
    assert_eq!(report.failed.len(), 1);
    assert!(f.server.writes.lock().unwrap().is_empty());
    assert_eq!(f.remote().items, keys("ABCZ"));
    f.assert_items("ABCX").await;
}
