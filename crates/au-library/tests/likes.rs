//! Likes through the same scan and outbox paths as the app, with a controlled clock.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::library::{LikeHook, StateField};
use au_contracts::model::TrackState;
use au_contracts::provider::{Capabilities, MediaProvider, RemoteTrack, SourceConfig, SourceKind};
use au_contracts::rt::Runtime;
use au_library::ingest::{CancelToken, Ingest};
use au_library::likes::LikeSync;
use au_library::matching::key_track;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::outbox::OutboxRepo;
use au_store::sources::SourceRepo;
use au_store::state::{STATE_LANE, StateRepo};
use au_testkit::{FakeProvider, FakeProviders, FakeRuntime, START, library};
use fastrand::Rng;
use tokio::sync::watch;

const A: SourceId = SourceId(1);
const B: SourceId = SourceId(2);

fn liked(on: bool) -> StateField {
    StateField::Liked { on }
}

fn rating(stars: u8) -> StateField {
    StateField::Rating {
        stars: (stars > 0).then_some(stars),
    }
}

fn song(item: &str) -> RemoteTrack {
    let mut row = library(7, 1).pop().unwrap();
    row.item = item.into();
    row.title = "Old".into();
    row.artists = vec!["Singer".into()];
    row.album = Some("Album".into());
    row.track_no = Some(1);
    row
}

fn server(rt: &Arc<FakeRuntime>, id: SourceId, items: &[&str], delay: u64) -> Arc<FakeProvider> {
    Arc::new(
        FakeProvider::with(items.iter().map(|item| song(item)).collect())
            .id(id)
            .capabilities(
                Capabilities::INDEXABLE | Capabilities::CHANGE_FEED | Capabilities::LIKES | Capabilities::RATINGS,
            )
            .latency(rt.clone(), delay),
    )
}

struct Device {
    rt: Arc<FakeRuntime>,
    db: Db,
    sync: LikeSync,
    lib: LibraryRepo,
}

impl Device {
    fn new(rt: &Arc<FakeRuntime>, sources: &[Arc<FakeProvider>]) -> Self {
        let cfg = DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        };
        let db = rt.block_on(Db::open(cfg, rt.clone())).unwrap();
        let providers = FakeProviders::new(sources.iter().map(|p| p.clone() as Arc<dyn MediaProvider>).collect());
        let device = Self {
            rt: rt.clone(),
            sync: LikeSync::new(db.clone(), Arc::new(providers), rt.clone()),
            lib: LibraryRepo::new(db.clone()),
            db,
        };
        for p in sources {
            assert_eq!(device.source(SourceKind::Subsonic), p.source());
            device.write(p.source(), &p.tracks());
        }
        device
    }

    fn source(&self, kind: SourceKind) -> SourceId {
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
        self.rt
            .block_on(SourceRepo::new(self.db.clone()).add(config, START))
            .unwrap()
    }

    fn write(&self, id: SourceId, rows: &[RemoteTrack]) {
        let keyed = rows.iter().map(|row| key_track(id, row, None)).collect();
        self.rt.block_on(self.lib.upsert(id, keyed)).unwrap();
    }

    fn track(&self, id: SourceId, item: &str) -> TrackId {
        self.rt.block_on(self.lib.item_tracks(id, vec![item.into()])).unwrap()[0]
    }

    fn state(&self, track: TrackId) -> TrackState {
        self.rt.block_on(self.lib.track(track)).unwrap().state
    }

    fn user(&self, track: TrackId, field: StateField) {
        self.rt.block_on(async {
            let _edit = self.sync.edit().await;
            let out = self.sync.outgoing(track, field).await.unwrap();
            StateRepo::new(self.db.clone())
                .set_state(vec![track], field, out, self.rt.unix_ms())
                .await
                .unwrap();
        });
    }

    fn scan(&self, p: &FakeProvider) -> bool {
        self.rt.advance_ms(1);
        let ingest = Ingest::new(
            self.db.clone(),
            self.rt.clone(),
            None,
            Some(Arc::new(self.sync.clone())),
        );
        self.rt
            .block_on(ingest.run(p, false, watch::channel(Default::default()).0, CancelToken::new()))
            .unwrap()
            .cursor_saved
    }

    fn finish(&self, id: SourceId, began: UnixMs, rows: &[RemoteTrack]) -> bool {
        self.write(id, rows);
        let items = rows.iter().map(|row| row.item.clone()).collect();
        self.rt.block_on(self.sync.scanned(id, items, began)).unwrap()
    }

    fn pending(&self) -> usize {
        self.rt
            .block_on(OutboxRepo::new(self.db.clone()).due(STATE_LANE, UnixMs::MAX, u32::MAX))
            .unwrap()
            .len()
    }

    fn flush(&self) {
        self.rt.block_on(self.sync.flush()).unwrap();
    }

    fn send(&self) {
        let sync = self.sync.clone();
        self.rt
            .spawn(
                "send",
                Box::pin(async move {
                    sync.flush().await.unwrap();
                }),
            )
            .detach();
        self.rt.run_until_idle();
    }
}

#[test]
fn like_goes_to_every_version() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x", "y"], 5);
    let b = server(&rt, B, &["x"], 7);
    let d = Device::new(&rt, &[a.clone(), b.clone()]);
    d.user(d.track(A, "x"), liked(true));
    assert_eq!(d.pending(), 3);
    d.flush();
    assert!(a.tracks().iter().chain(&b.tracks()).all(|t| t.liked == Some(true)));
    assert_eq!(d.pending(), 0);
}

#[test]
fn change_over_there_arrives() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x", "y"], 2);
    let b = server(&rt, B, &["x"], 3);
    let d = Device::new(&rt, &[a.clone(), b.clone()]);
    let track = d.track(A, "x");
    assert!(d.scan(&a) && d.scan(&b));
    for on in [true, false] {
        rt.block_on(a.set_liked("x", on)).unwrap();
        assert!(d.scan(&a));
        assert_eq!(d.state(track).liked, on);
        assert_eq!(d.pending(), 2);
        d.flush();
        assert_eq!(a.tracks()[1].liked, Some(on));
        assert_eq!(b.tracks()[0].liked, Some(on));
    }
}

#[test]
fn waiting_change_wins() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x"], 1);
    let d = Device::new(&rt, std::slice::from_ref(&a));
    let track = d.track(A, "x");
    assert!(d.scan(&a));
    d.user(track, liked(false));
    rt.block_on(a.set_liked("x", true)).unwrap();
    assert!(!d.scan(&a));
    assert!(!d.state(track).liked);
    d.flush();
    assert_eq!(a.tracks()[0].liked, Some(false));
}

#[test]
fn one_at_a_time() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x"], 100);
    let mut other = song("y");
    other.title = "Another".into();
    a.put(other);
    let d = Device::new(&rt, std::slice::from_ref(&a));
    let x = d.track(A, "x");
    d.user(x, liked(true));
    d.send();
    d.user(x, liked(false));
    d.user(x, rating(3));
    d.user(d.track(A, "y"), liked(true));
    d.send();
    rt.advance_ms(99);
    let calls = a.calls();
    assert_eq!(calls.len(), 3);
    assert!(calls.contains(&"set_liked x true".into()));
    assert!(calls.contains(&"set_rating x Some(3)".into()));
    assert!(calls.contains(&"set_liked y true".into()));
    rt.advance_ms(1);
    assert_eq!(a.calls()[3], "set_liked x false");
    rt.advance_ms(100);
    assert_eq!(a.tracks()[0].liked, Some(false));
    assert_eq!(d.pending(), 0);
}

#[test]
fn timeout_releases_only_the_request_it_answered() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x"], 60_000);
    let d = Device::new(&rt, std::slice::from_ref(&a));
    let track = d.track(A, "x");
    let worker = d.sync.start();
    rt.run_until_idle();
    d.user(track, liked(true));
    d.sync.wake();
    rt.advance_ms(1);
    d.user(track, liked(false));
    d.user(track, rating(4));
    d.sync.wake();
    rt.advance_ms(29_998);
    assert_eq!(a.calls(), ["set_liked x true", "set_rating x Some(4)"]);
    rt.advance_ms(1);
    assert_eq!(a.calls()[2], "set_liked x false");
    assert_eq!(d.pending(), 2);
    drop(worker);
    // Cancellation also releases both keys for a new worker.
    d.send();
    assert_eq!(a.calls().len(), 5);
    rt.advance_ms(30_000);
    assert_eq!(d.pending(), 2);
    assert!(rt.tasks().is_empty());
}

#[test]
fn first_sync_unites() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x", "y"], 2);
    let b = server(&rt, B, &["x"], 3);
    let mut remote = song("x");
    remote.liked = Some(true);
    remote.rating = Some(2);
    a.put(remote);
    let d = Device::new(&rt, &[a.clone(), b.clone()]);
    let track = d.track(A, "x");
    rt.block_on(StateRepo::new(d.db.clone()).set_state(vec![track], rating(5), vec![], START))
        .unwrap();
    d.scan(&a);
    d.scan(&b);
    d.flush();
    assert!(d.state(track).liked);
    assert_eq!(d.state(track).rating, Some(5));
    for p in [a, b] {
        assert!(
            p.tracks()
                .iter()
                .all(|row| row.liked == Some(true) && row.rating == Some(5))
        );
        assert!(!p.calls().iter().any(|call| call.ends_with(" false")));
    }
}

#[test]
fn a_song_of_its_own_keeps_its_like() {
    for waiting in [false, true] {
        let rt = FakeRuntime::new();
        let a = server(&rt, A, &["x"], 10);
        let d = Device::new(&rt, std::slice::from_ref(&a));
        let local = d.source(SourceKind::Local);
        d.write(local, &[song("file")]);
        let old = d.track(local, "file");
        d.user(old, liked(true));
        d.send();
        if !waiting {
            rt.advance_ms(10);
        }
        let mut moved = a.tracks().remove(0);
        moved.title = "New".into();
        a.put(moved);
        if waiting {
            assert!(!d.finish(A, rt.unix_ms(), &a.tracks()));
            rt.advance_ms(10);
        }
        assert!(d.scan(&a));
        let new = d.track(A, "x");
        assert_ne!(new, old);
        assert!(d.state(new).liked && d.state(old).liked);
        d.flush();
        assert_eq!(a.tracks()[0].liked, Some(true));
        assert!(!a.calls().contains(&"set_liked x false".into()));
    }

    for moved in [false, true] {
        let rt = FakeRuntime::new();
        let a = server(&rt, A, &["x"], 10);
        let d = Device::new(&rt, std::slice::from_ref(&a));
        d.write(d.source(SourceKind::Local), &[song("file")]);
        let track = d.track(A, "x");
        d.user(track, liked(true));
        d.flush();
        rt.advance_ms(1);
        let began = rt.unix_ms();
        let mut stale = a.tracks();
        if moved {
            stale[0].title = "New".into();
        }
        d.user(track, liked(false));
        d.flush();
        assert!(!d.finish(A, began, &stale));
        let after = d.track(A, "x");
        assert_eq!(track != after, moved);
        assert!(!d.state(track).liked && !d.state(after).liked);
        assert_eq!(d.pending(), 0);
    }
}

#[test]
fn partial_scans_lose_nothing() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x"], 1);
    let mut y = song("y");
    y.title = "Another".into();
    a.put(y);
    let d = Device::new(&rt, std::slice::from_ref(&a));
    assert!(d.scan(&a));
    let x = d.track(A, "x");
    let y = d.track(A, "y");
    let cursor = || rt.block_on(SourceRepo::new(d.db.clone()).cursor(A)).unwrap();
    let before = cursor();
    d.user(x, liked(true));
    rt.block_on(a.set_rating("x", Some(4))).unwrap();
    rt.block_on(a.set_liked("y", true)).unwrap();
    assert!(!d.scan(&a));
    assert_eq!(cursor(), before);
    assert!(d.state(y).liked);
    assert_eq!(d.state(x).rating, Some(4));
    d.flush();
    assert!(d.scan(&a));
    assert_ne!(cursor(), before);
    // The last scan saw x liked. A scan reporting only y cannot undo a later confirmation for x.
    d.user(x, liked(false));
    d.flush();
    rt.advance_ms(1);
    assert!(d.finish(A, rt.unix_ms(), &a.tracks()[1..]));
    assert!(!d.state(x).liked);
}

#[test]
fn half_star_servers() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x"], 1);
    let b = server(&rt, B, &["x"], 1);
    let d = Device::new(&rt, &[a.clone(), b.clone()]);
    assert!(d.scan(&a) && d.scan(&b));
    let x = d.track(A, "x");
    // The provider boundary speaks whole stars even when the wire counts half stars.
    for stars in [1, 2, 3, 4, 5, 0] {
        d.user(x, rating(stars));
        d.flush();
        let halves = a.tracks()[0].rating.unwrap() * 2;
        assert_eq!(halves, stars * 2);
        assert!(d.scan(&a));
        assert_eq!(d.pending(), 0);
        let changed = 10 - halves;
        rt.block_on(a.set_rating("x", (changed > 0).then_some(changed / 2)))
            .unwrap();
        assert!(d.scan(&a));
        d.flush();
        assert_eq!(d.state(x).rating.unwrap_or(0) * 2, changed);
        assert_eq!(b.tracks()[0].rating.unwrap() * 2, changed);
        assert!(d.scan(&b));
        assert_eq!(d.pending(), 0);
    }
}

#[test]
fn source_without_ratings() {
    let rt = FakeRuntime::new();
    let a = Arc::new(FakeProvider::with(vec![song("x")]).capabilities(Capabilities::INDEXABLE | Capabilities::LIKES));
    let d = Device::new(&rt, std::slice::from_ref(&a));
    let x = d.track(A, "x");
    d.user(x, rating(4));
    assert!(d.scan(&a));
    d.flush();
    assert_eq!(d.pending(), 0);
    assert_eq!(d.state(x).rating, Some(4));
    assert_eq!(a.calls(), ["scan"]);
}

#[test]
fn retry_reconnect_and_permanent_refusal() {
    let rt = FakeRuntime::new();
    let a = server(&rt, A, &["x"], 1);
    let d = Device::new(&rt, std::slice::from_ref(&a));
    let x = d.track(A, "x");
    let _worker = d.sync.start();
    rt.run_until_idle();
    a.go_offline(true);
    d.user(x, liked(true));
    d.sync.wake();
    rt.advance_ms(1);
    assert_eq!(d.pending(), 1);
    a.go_offline(false);
    rt.advance_ms(300_001);
    assert_eq!(d.pending(), 0);
    assert_eq!(a.tracks()[0].liked, Some(true));
    a.go_offline(true);
    d.user(x, liked(false));
    d.sync.wake();
    rt.advance_ms(5_001);
    a.go_offline(false);
    d.sync.wake();
    rt.advance_ms(1);
    assert_eq!(a.tracks()[0].liked, Some(false));
    for code in [ErrorCode::PermissionDenied, ErrorCode::NotFound] {
        a.fail_next(CoreError::new(code, "refused"));
        d.user(x, liked(true));
        d.sync.wake();
        rt.advance_ms(1);
        assert_eq!(d.pending(), 0);
    }
}

#[test]
fn every_case_of_songs_py() {
    let mut rng = Rng::with_seed(7);
    let rt = FakeRuntime::new();
    let servers = [server(&rt, A, &["x", "y"], 4), server(&rt, B, &["x"], 7)];
    let d = Device::new(&rt, &servers);
    let x = d.track(A, "x");
    let settle = || {
        rt.advance_ms(20);
        for _ in 0..4 {
            for p in &servers {
                d.scan(p);
            }
            d.flush();
        }
        assert_eq!(d.pending(), 0);
        let on = d.state(x).liked;
        assert!(servers.iter().flat_map(|p| p.tracks()).all(|t| t.liked == Some(on)));
        on
    };
    for _ in 0..64 {
        let mut mine = None;
        let mut looks = [None, None];
        for _ in 0..rng.usize(1..14) {
            rt.advance_ms(1);
            let i = rng.usize(..2);
            let p = &servers[i];
            match rng.usize(..6) {
                0 => {
                    let on = rng.bool();
                    d.user(x, liked(on));
                    mine = Some(on);
                }
                1 => {
                    let mut rows = p.tracks();
                    let index = rng.usize(..rows.len());
                    let mut row = rows.swap_remove(index);
                    row.liked = Some(rng.bool());
                    p.put(row);
                    mine = None;
                }
                2 => d.send(),
                3 => rt.advance_ms(rng.usize(1..9) as u64),
                4 => {
                    looks[i].get_or_insert_with(|| (rt.unix_ms(), p.tracks()));
                }
                _ => {
                    if let Some((began, rows)) = looks[i].take() {
                        d.finish(p.source(), began, &rows);
                    }
                }
            }
            if let Some(on) = mine {
                assert_eq!(d.state(x).liked, on);
            }
        }
        rt.advance_ms(20);
        for (p, look) in servers.iter().zip(looks) {
            if let Some((began, rows)) = look {
                d.finish(p.source(), began, &rows);
            }
        }
        if let Some(on) = mine {
            assert_eq!(d.state(x).liked, on);
        }
        let agreed = settle();
        assert!(mine.is_none_or(|on| on == agreed));
        if rng.bool() {
            d.user(x, liked(!agreed));
            d.flush();
        }
        let wish = rng.bool();
        if rng.bool() {
            d.user(x, liked(wish));
        } else {
            let p = &servers[rng.usize(..2)];
            rt.block_on(p.set_liked("x", wish)).unwrap();
        }
        assert_eq!(settle(), wish);
    }
}

#[test]
fn two_devices_and_one_server() {
    let rt = FakeRuntime::new();
    let mut rng = Rng::with_seed(71);
    let a = server(&rt, A, &["x"], 5);
    let mut y = song("y");
    y.track_no = Some(2);
    a.put(y);
    let devices = [0, 1].map(|_| Device::new(&rt, std::slice::from_ref(&a)));
    for d in &devices {
        assert!(d.scan(&a));
        let local = d.source(SourceKind::Local);
        assert_eq!(local, B);
        d.write(local, &a.tracks());
    }
    for turn in 0..48 {
        for _ in 0..rng.usize(1..14) {
            let d = &devices[rng.usize(..2)];
            let item = if rng.bool() { "x" } else { "y" };
            match rng.usize(..5) {
                0 => {
                    let track = d.track(A, item);
                    let on = rng.bool();
                    d.user(track, liked(on));
                    assert_eq!(d.state(track).liked, on);
                }
                1 => d.send(),
                2 => rt.advance_ms(3),
                3 => {
                    d.scan(&a);
                }
                _ => {
                    rt.block_on(a.set_liked(item, rng.bool())).unwrap();
                }
            }
        }
        rt.advance_ms(20);
        for d in &devices {
            d.flush();
        }
        for d in &devices {
            assert!(d.scan(&a));
            assert_eq!(d.pending(), 0);
            for row in a.tracks() {
                assert_eq!(Some(d.state(d.track(A, &row.item)).liked), row.liked);
            }
        }
        // A final single edit must reach both devices and only that song.
        let wish = rng.bool();
        let editor = &devices[rng.usize(..2)];
        editor.user(editor.track(A, "x"), liked(wish));
        editor.flush();
        let expected = [Some(wish), a.tracks()[1].liked];
        for d in &devices {
            assert!(d.scan(&a));
        }

        // As in real() and life(), change tags one source at a time. Neither
        // place on the album may swallow the other or lose its user's like.
        let mut rows = a.tracks();
        for row in &mut rows {
            row.album = Some(format!("Album {turn}"));
            a.put(row.clone());
        }
        for d in &devices {
            let before = [d.track(A, "x"), d.track(A, "y")];
            assert_ne!(before[0], before[1]);
            let local_first = rng.bool();
            if local_first {
                d.write(B, &rows);
            }
            assert!(d.scan(&a));
            if !local_first {
                d.write(B, &rows);
            }
            d.flush();
            for (i, row) in a.tracks().iter().enumerate() {
                let track = d.track(A, &row.item);
                assert_eq!(track, d.track(B, &row.item));
                assert!(before.contains(&track));
                assert_eq!(Some(d.state(track).liked), expected[i]);
                assert_eq!(row.liked, expected[i]);
            }
            assert_ne!(d.track(A, "x"), d.track(A, "y"));
            assert_eq!(d.pending(), 0);
        }
    }
}
