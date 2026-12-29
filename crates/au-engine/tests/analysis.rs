//! Analysis through discovery, the query router and the real store.
#![cfg(test)]
#![cfg(feature = "analysis")]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_analysis::jobs::ALGO_VERSION;
use au_contracts::engine::{EngineApi, Intent, PlayStatus, Query, QueryResult, SettingKey, SettingsIntent};
use au_contracts::ids::{SourceId, TrackId, VersionId};
use au_contracts::model::{AudioFormat, Codec};
use au_contracts::platform::Battery;
use au_contracts::provider::{SourceConfig, SourceKind, StreamSource};
use au_contracts::rt::{BoxFut, Runtime as _};
use au_engine::spine::{EngineCx, Event, Filled, Modules, Part};
use au_engine::{Engine, EngineBuilder};
use au_library::matching::key_track;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{MediaRepo, TrackAnalysis};
use au_store::settings::SettingsRepo;
use au_store::sources::SourceRepo;
use au_testkit::audio_files::{sine, wav};
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, START, library};
use tempfile::TempDir;

struct Kit {
    rt: Arc<FakeRuntime>,
    platform: Arc<FakePlatform>,
    engine: Engine,
    repo: MediaRepo,
    source: SourceId,
    provider: Arc<FakeProvider>,
    ids: Vec<TrackId>,
    _dir: TempDir,
}

impl Kit {
    fn new(kind: SourceKind, enabled: bool, count: usize) -> Self {
        Self::with(kind, enabled, count, Filled)
    }

    fn with(kind: SourceKind, enabled: bool, count: usize, modules: impl Modules) -> Self {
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
        rt.block_on(SettingsRepo::new(db.clone()).set(SettingKey::LibraryAnalysis, serde_json::json!(enabled)))
            .unwrap();
        let config = SourceConfig {
            id: SourceId(0),
            kind,
            name: "Songs".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({}),
        };
        let source = rt.block_on(SourceRepo::new(db.clone()).add(config, START)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut tracks = library(9, count);
        for (i, track) in tracks.iter_mut().enumerate() {
            let path = dir.path().join(format!("{i}.wav"));
            std::fs::write(&path, wav(&sine(440.0, 1.0, 8000), 8000, 1)).unwrap();
            track.title = format!("Track {i}");
            track.path = Some(path.to_string_lossy().into_owned());
            track.duration_ms = 1000;
            track.format = AudioFormat {
                codec: Codec::Wav,
                sample_rate_hz: Some(8000),
                channels: Some(1),
                bit_depth: Some(16),
                bitrate_kbps: None,
            };
        }
        let library = LibraryRepo::new(db.clone());
        let keyed = tracks.iter().map(|track| key_track(source, track, None)).collect();
        rt.block_on(library.upsert(source, keyed)).unwrap();
        let items = tracks.iter().map(|track| track.item.clone()).collect();
        let ids = rt.block_on(library.item_tracks(source, items)).unwrap();
        let platform = FakePlatform::new();
        let engine = EngineBuilder {
            rt: rt.clone(),
            platform: platform.clone(),
            files: FakeFiles::new(),
            db: Some(db.clone()),
            net: None,
            audio: FakeAudio::new(rt.clone()),
            factories: Default::default(),
            hooks: Default::default(),
        }
        .build_with(modules);
        rt.block_on(engine.ready());
        rt.run_until_idle();
        // A slow resolve lets two requests overlap on the fake clock.
        let provider = Arc::new(FakeProvider::with(tracks).id(source).latency(rt.clone(), 100));
        engine.cx(Part::Discovery).providers.put(provider.clone());
        Self {
            rt,
            platform,
            engine,
            repo: MediaRepo::new(db),
            source,
            provider,
            ids,
            _dir: dir,
        }
    }

    fn enable(&self, on: bool) {
        self.engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::LibraryAnalysis,
            value: serde_json::json!(on),
        }));
        self.rt.run_until_idle();
    }

    fn row(&self, index: usize) -> Option<TrackAnalysis> {
        self.rt.block_on(self.repo.analysis(self.ids[index])).unwrap()
    }

    fn opens(&self) -> usize {
        self.provider
            .calls()
            .iter()
            .filter(|call| call.starts_with("resolve "))
            .count()
    }

    fn query(&self, index: usize) -> Query {
        Query::Waveform { track: self.ids[index] }
    }

    fn waveform(&self, index: usize) -> Vec<u8> {
        let QueryResult::Waveform(peaks) = self.rt.block_on(self.engine.query(self.query(index))).unwrap() else {
            panic!("expected waveform");
        };
        peaks
    }
}

#[test]
fn starts_after_a_delay_and_publishes_once() {
    let kit = Kit::new(SourceKind::Local, true, 3);
    let library = &kit.engine.slices().library;
    let revision = library.borrow().revision;
    kit.rt.advance_ms(19_999);
    assert_eq!(kit.opens(), 0);
    kit.rt.advance_ms(1);
    assert_eq!(kit.opens(), 2);
    kit.rt.advance_ms(100);
    assert_eq!(library.borrow().revision, revision);
    kit.rt.advance_ms(100);
    for i in 0..3 {
        let row = kit.row(i).unwrap();
        assert_eq!(row.algo_version, ALGO_VERSION);
        assert_eq!(row.peaks.unwrap().len(), 400);
    }
    assert_eq!(library.borrow().analysed, 3);
    assert_eq!(library.borrow().revision, revision + 1);
}

#[test]
fn switching_off_cancels_a_pass_and_switching_on_restarts_it() {
    let kit = Kit::new(SourceKind::Local, false, 1);
    kit.rt.advance_ms(30_000);
    assert_eq!(kit.opens(), 0);
    kit.enable(true);
    assert_eq!(kit.opens(), 1);
    kit.enable(false);
    kit.rt.advance_ms(1000);
    assert!(kit.row(0).is_none());
    kit.enable(true);
    kit.rt.advance_ms(100);
    assert!(kit.row(0).unwrap().peaks.is_some());
    assert_eq!(kit.opens(), 2);
}

#[test]
fn low_battery_pauses_and_charging_resumes() {
    let kit = Kit::new(SourceKind::Local, true, 1);
    kit.platform.set_battery(Some(Battery {
        percent: 40,
        charging: false,
    }));
    kit.rt.advance_ms(25_000);
    assert_eq!(kit.opens(), 0);
    kit.platform.set_battery(Some(Battery {
        percent: 41,
        charging: false,
    }));
    kit.rt.run_until_idle();
    assert_eq!(kit.opens(), 1);
    kit.platform.set_battery(Some(Battery {
        percent: 10,
        charging: false,
    }));
    kit.rt.advance_ms(500);
    assert!(kit.row(0).is_none());
    kit.platform.set_battery(Some(Battery {
        percent: 10,
        charging: true,
    }));
    kit.rt.advance_ms(200);
    assert!(kit.row(0).unwrap().peaks.is_some());
}

#[test]
fn playback_limits_the_pass_to_one_worker() {
    let kit = Kit::new(SourceKind::Local, false, 2);
    let cx = kit.engine.cx(Part::Discovery);
    cx.slices.playback.update(|slice| slice.status = PlayStatus::Playing);
    kit.enable(true);
    assert_eq!(kit.opens(), 1);
    cx.slices.playback.update(|slice| slice.status = PlayStatus::Paused);
    kit.rt.run_until_idle();
    assert_eq!(kit.opens(), 2);
}

#[test]
fn scan_retries_a_missing_file_after_the_last_notification() {
    let kit = Kit::new(SourceKind::Local, true, 1);
    kit.provider.go_offline(true);
    kit.rt.advance_ms(21_000);
    assert!(kit.row(0).is_none());
    kit.provider.go_offline(false);
    let scan = || {
        kit.engine
            .cx(Part::Sources)
            .emit(Event::ScanFinished { source: kit.source })
    };
    scan();
    kit.rt.advance_ms(3000);
    scan();
    kit.rt.advance_ms(3000);
    assert_eq!(kit.opens(), 1);
    kit.rt.advance_ms(1500);
    assert!(kit.row(0).unwrap().peaks.is_some());
}

#[test]
fn server_path_is_never_opened_even_if_it_exists_here() {
    let kit = Kit::new(SourceKind::Subsonic, true, 1);
    kit.rt.advance_ms(30_000);
    assert!(kit.waveform(0).is_empty());
    assert_eq!(kit.opens(), 0);
    assert!(kit.row(0).is_none());
}

#[test]
fn a_failed_local_waveform_can_be_retried_during_the_same_play() {
    let kit = Kit::new(SourceKind::Local, false, 1);
    let cx = kit.engine.cx(Part::Discovery);
    let song = kit.rt.block_on(cx.library().track(kit.ids[0])).unwrap();
    cx.slices.playback.update(|slice| {
        slice.version = Some(song.versions[0].id);
        slice.track = Some(song);
    });
    kit.provider.go_offline(true);
    let answer = Arc::new(std::sync::Mutex::new(None));
    let output = answer.clone();
    let query = kit.engine.query(kit.query(0));
    let _request = kit.rt.spawn(
        "ask",
        Box::pin(async move {
            *output.lock().unwrap() = Some(query.await.unwrap());
        }),
    );
    kit.rt.advance_ms(5_000);
    assert!(matches!(&*answer.lock().unwrap(), Some(QueryResult::Waveform(peaks)) if peaks.is_empty()));
    kit.provider.go_offline(false);
    assert_eq!(kit.waveform(0).len(), 400);
}

#[test]
fn waveform_finds_a_cache_copy_published_after_the_stream_event_was_missed() {
    #[derive(Clone, Default)]
    struct Copies(Arc<std::sync::OnceLock<(VersionId, String)>>);
    impl Modules for Copies {
        fn local<'a>(&'a self, _: &'a EngineCx, version: VersionId) -> BoxFut<'a, Option<StreamSource>> {
            Box::pin(async move {
                let (id, path) = self.0.get()?;
                (*id == version).then(|| StreamSource::File { path: path.clone() })
            })
        }
    }

    let copies = Copies::default();
    let kit = Kit::with(SourceKind::Subsonic, false, 1, copies.clone());
    let cx = kit.engine.cx(Part::Discovery);
    let song = kit.rt.block_on(cx.library().track(kit.ids[0])).unwrap();
    let version = song.versions[0].id;
    cx.slices.playback.update(|slice| {
        slice.track = Some(song);
        slice.version = Some(version);
    });
    let request = kit.engine.query(kit.query(0));
    kit.rt.advance_ms(5_000);
    assert!(kit.row(0).is_none());
    let path = kit._dir.path().join("0.wav").to_string_lossy().into_owned();
    copies.0.set((version, path)).unwrap();
    // No change to availability, play, buffered spans or total cache size.
    kit.rt.advance_ms(2_000);
    let peaks = kit.row(0).expect("measured the completed copy").peaks.unwrap();
    assert_eq!(peaks.len(), 400);
    assert_eq!(kit.rt.block_on(request).unwrap(), QueryResult::Waveform(peaks));
    assert_eq!(kit.opens(), 0);
}

#[test]
fn a_streamed_song_gets_its_waveform_when_all_of_it_is_here() {
    let kit = Kit::new(SourceKind::Subsonic, false, 2);
    let cx = kit.engine.cx(Part::Discovery);
    let songs = kit.rt.block_on(cx.library().track(kit.ids[0])).unwrap();
    let format = songs.versions[0].format;
    cx.slices.playback.update(|slice| slice.track = Some(songs));
    let answer = Arc::new(std::sync::Mutex::new(None));
    let ask = |index: usize| {
        let (query, answer) = (kit.engine.query(kit.query(index)), answer.clone());
        kit.rt.spawn(
            "ask",
            Box::pin(async move { *answer.lock().unwrap() = Some(query.await.unwrap()) }),
        )
    };
    let asked = ask(0);
    kit.rt.advance_ms(5_000);
    assert!(answer.lock().unwrap().is_none(), "it may still come");

    let path = kit._dir.path().join("stream.part");
    std::fs::write(&path, wav(&sine(440.0, 1.0, 8000), 8000, 1)).unwrap();
    let arrived = |index: usize| Event::StreamArrived {
        track: kit.ids[index],
        format,
        path: path.to_string_lossy().into_owned(),
    };
    kit.engine.cx(Part::Library).emit(arrived(0));
    kit.rt.run_until_idle();
    // As when the song is over: whoever has the file open keeps it.
    std::fs::remove_file(&path).unwrap();
    kit.rt.advance_ms(1_000);
    let Some(QueryResult::Waveform(peaks)) = answer.lock().unwrap().take() else {
        panic!("expected a waveform");
    };
    assert_eq!(peaks.len(), 400);
    assert_eq!(kit.row(0).unwrap().peaks, Some(peaks));
    assert_eq!(kit.opens(), 0, "nothing was asked of the server");
    drop(asked);

    // Nobody waits for a song that has been left.
    let other = kit.rt.block_on(cx.library().track(kit.ids[1])).unwrap();
    cx.slices.playback.update(|slice| slice.track = Some(other));
    let _asked = ask(1);
    kit.rt.run_until_idle();
    cx.slices.playback.update(|slice| slice.track = None);
    kit.rt.run_until_idle();
    assert_eq!(answer.lock().unwrap().take(), Some(QueryResult::Waveform(Vec::new())));
}

#[test]
fn concurrent_requests_share_one_measurement_even_with_analysis_off() {
    let kit = Kit::new(SourceKind::Local, false, 1);
    let first = kit.engine.query(kit.query(0));
    let second = kit.engine.query(kit.query(0));
    let answer = kit.rt.block_on(first).unwrap();
    assert_eq!(kit.rt.block_on(second).unwrap(), answer);
    let QueryResult::Waveform(peaks) = answer else {
        panic!("expected waveform")
    };
    assert_eq!(peaks.len(), 400);
    assert!(peaks.contains(&255));
    let mut row = kit.row(0).unwrap();
    assert_eq!(row.peaks.as_ref(), Some(&peaks));
    assert_eq!(kit.waveform(0), peaks);
    assert_eq!(kit.opens(), 1);
    row.algo_version = ALGO_VERSION - 1;
    row.peaks = Some(vec![0; 400]);
    kit.rt.block_on(kit.repo.save_analysis(row)).unwrap();
    assert_eq!(kit.waveform(0), peaks);
    assert_eq!(kit.opens(), 2);
}

#[test]
fn dropping_the_last_request_cancels_its_measurement() {
    let kit = Kit::new(SourceKind::Local, false, 1);
    let request = kit.engine.query(kit.query(0));
    kit.rt.run_until_idle();
    assert_eq!(kit.opens(), 1);
    drop(request);
    kit.rt.advance_ms(500);
    assert!(kit.row(0).is_none());
    assert_eq!(kit.waveform(0).len(), 400);
    assert_eq!(kit.opens(), 2);
}

#[test]
fn only_the_newest_waiting_song_is_measured() {
    let kit = Kit::new(SourceKind::Local, false, 3);
    let first = kit.engine.query(kit.query(0));
    kit.rt.run_until_idle();
    let old = kit.engine.query(kit.query(1));
    kit.rt.run_until_idle();
    let newest = kit.engine.query(kit.query(2));
    kit.rt.run_until_idle();
    assert_eq!(kit.opens(), 1);
    assert_eq!(kit.rt.block_on(old).unwrap(), QueryResult::Waveform(Vec::new()));
    kit.rt.block_on(first).unwrap();
    kit.rt.block_on(newest).unwrap();
    assert_eq!(kit.opens(), 2);
    assert!(kit.row(0).is_some());
    assert!(kit.row(1).is_none());
    assert!(kit.row(2).is_some());
}
