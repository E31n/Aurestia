//! The system player shows what plays and hands its buttons back.
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::{
    EngineApi, Intent, PlaybackIntent, PlaybackSlice, PlayStatus, QueueIntent, QueueSlice, ShuffleMode,
};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, ArtistId, CoverId, TrackId};
use au_contracts::model::{AlbumRef, ArtistRef, Track};
use au_contracts::rt::{BoxFut, Runtime};
use au_platform::media_controls::{
    CoverPath, MediaControls, PlaybackState, ShellEvent, Song, System, SystemEvent, SystemHandler,
};
use au_testkit::{FakeEngine, FakeRuntime};

const DURATION_MS: u32 = 180_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn track(id: i64, title: &str, artist: &str, album: &str, cover: Option<i64>) -> Track {
    Track {
        id: TrackId(id),
        title: title.into(),
        artists: vec![ArtistRef {
            id: ArtistId(id),
            name: artist.into(),
        }],
        album: Some(AlbumRef {
            id: AlbumId(id),
            title: album.into(),
        }),
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: DURATION_MS,
        cover: cover.map(CoverId),
        versions: Vec::new(),
        state: Default::default(),
        trim: Default::default(),
        bpm: None,
        key: None,
    }
}

fn slice(status: PlayStatus, play: u64, track: Option<Track>, position_ms: u32, at_mono_ms: u64) -> PlaybackSlice {
    PlaybackSlice {
        status,
        play,
        track,
        position_ms,
        at_mono_ms,
        duration_ms: DURATION_MS,
        ..PlaybackSlice::default()
    }
}

#[derive(Default)]
struct FakeSystem {
    songs: Mutex<Vec<Option<Song>>>,
    playbacks: Mutex<Vec<PlaybackState>>,
    volumes: Mutex<Vec<f64>>,
    shuffles: Mutex<Vec<Option<bool>>>,
    handler: Mutex<Option<SystemHandler>>,
}

impl FakeSystem {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn press(&self, event: SystemEvent) {
        let handler = lock(&self.handler);
        let handler = handler.as_ref().expect("the fake system is attached");
        handler(event);
    }

    fn song(&self) -> Option<Song> {
        lock(&self.songs).last().cloned().flatten()
    }

    fn song_calls(&self) -> usize {
        lock(&self.songs).len()
    }

    fn playback(&self) -> Option<PlaybackState> {
        lock(&self.playbacks).last().copied()
    }

    fn playback_calls(&self) -> usize {
        lock(&self.playbacks).len()
    }

    fn volume(&self) -> Option<f64> {
        lock(&self.volumes).last().copied()
    }

    fn shuffle(&self) -> Option<bool> {
        lock(&self.shuffles).last().copied().flatten()
    }
}

impl System for FakeSystem {
    fn set_song(&self, song: Option<&Song>) -> Result<(), CoreError> {
        lock(&self.songs).push(song.cloned());
        Ok(())
    }

    fn set_playback(&self, playback: PlaybackState) -> Result<(), CoreError> {
        lock(&self.playbacks).push(playback);
        Ok(())
    }

    fn set_volume(&self, volume: f64) -> Result<(), CoreError> {
        lock(&self.volumes).push(volume);
        Ok(())
    }

    fn set_shuffle(&self, on: Option<bool>) -> Result<(), CoreError> {
        lock(&self.shuffles).push(on);
        Ok(())
    }

    fn attach(&self, handler: SystemHandler) -> Result<(), CoreError> {
        *lock(&self.handler) = Some(handler);
        Ok(())
    }
}

#[derive(Clone, Default)]
struct FakeCovers {
    paths: Arc<Mutex<BTreeMap<CoverId, String>>>,
    lookups: Arc<AtomicUsize>,
}

impl FakeCovers {
    fn insert(&self, id: CoverId, path: &str) {
        lock(&self.paths).insert(id, path.into());
    }

    fn lookups(&self) -> usize {
        self.lookups.load(Ordering::Relaxed)
    }
}

impl CoverPath for FakeCovers {
    fn cover_path(&self, id: CoverId) -> BoxFut<'_, Option<String>> {
        self.lookups.fetch_add(1, Ordering::Relaxed);
        let path = lock(&self.paths).get(&id).cloned();
        Box::pin(std::future::ready(path))
    }
}

fn start(
    engine: &Arc<FakeEngine>,
    rt: &Arc<FakeRuntime>,
    system: &Arc<FakeSystem>,
    covers: FakeCovers,
) -> MediaControls {
    let engine: Arc<dyn EngineApi> = Arc::clone(engine);
    let rt: Arc<dyn Runtime> = Arc::clone(rt);
    let system: Arc<dyn System> = Arc::clone(system);
    MediaControls::start_with_system(engine, rt, system, covers).expect("the media controls start")
}

#[test]
fn slice_to_metadata() {
    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    let system = FakeSystem::new();
    let covers = FakeCovers::default();
    covers.insert(CoverId(7), "/cache/covers/7.jpg");

    let first = track(1, "Night Drive", "Lumen", "Static Bloom", Some(7));
    engine.set_mono_ms(1_000);
    engine.set_playback(slice(PlayStatus::Playing, 3, Some(first.clone()), 12_000, 1_000));

    let controls = start(&engine, &rt, &system, covers.clone());
    rt.run_until_idle();

    assert_eq!(
        system.song(),
        Some(Song {
            title: "Night Drive".into(),
            artist: "Lumen".into(),
            album: Some("Static Bloom".into()),
            cover: Some("/cache/covers/7.jpg".into()),
            duration_ms: DURATION_MS,
        })
    );
    assert_eq!(system.playback(), Some(PlaybackState::Playing { position_ms: 12_000 }));
    assert_eq!(system.volume(), Some(f64::from(0.8_f32)));
    assert_eq!(covers.lookups(), 1);

    // Pausing keeps the song and sends only the new state and position.
    engine.set_mono_ms(1_500);
    engine.set_playback(slice(PlayStatus::Paused, 3, Some(first), 12_500, 1_500));
    rt.run_until_idle();
    assert_eq!(
        system.playback(),
        Some(PlaybackState::Paused { position_ms: 12_500 })
    );
    assert_eq!(system.song_calls(), 1);
    assert_eq!(covers.lookups(), 1);

    // A song without a cover clears the one before.
    let second = track(2, "Low Tide", "Lumen", "Static Bloom", None);
    engine.set_mono_ms(2_000);
    engine.set_playback(slice(PlayStatus::Playing, 4, Some(second), 0, 2_000));
    rt.run_until_idle();
    assert_eq!(
        system.song(),
        Some(Song {
            title: "Low Tide".into(),
            artist: "Lumen".into(),
            album: Some("Static Bloom".into()),
            cover: None,
            duration_ms: DURATION_MS,
        })
    );
    assert_eq!(system.playback(), Some(PlaybackState::Playing { position_ms: 0 }));
    assert_eq!(system.song_calls(), 2);

    // Nothing playing clears the system player.
    engine.set_playback(PlaybackSlice::default());
    rt.run_until_idle();
    assert_eq!(system.song(), None);
    assert_eq!(system.playback(), Some(PlaybackState::Stopped));
    assert_eq!(system.song_calls(), 3);
    assert_eq!(system.playback_calls(), 4);

    drop(controls);
}

#[test]
fn buttons_to_intents() {
    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    let system = FakeSystem::new();
    engine.set_playback(slice(
        PlayStatus::Playing,
        7,
        Some(track(1, "Night Drive", "Lumen", "Static Bloom", None)),
        1_000,
        0,
    ));

    let controls = start(&engine, &rt, &system, FakeCovers::default());
    rt.run_until_idle();

    // A shell handler set after an event still gets it.
    system.press(SystemEvent::Raise);
    let shell: Arc<Mutex<Vec<ShellEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shell);
    controls.on_shell_event(move |event| lock(&seen).push(event));
    assert_eq!(*lock(&shell), vec![ShellEvent::Raise]);

    let cases = [
        (SystemEvent::Play, Intent::Playback(PlaybackIntent::Play)),
        (SystemEvent::Pause, Intent::Playback(PlaybackIntent::Pause)),
        (SystemEvent::Toggle, Intent::Playback(PlaybackIntent::Toggle)),
        (SystemEvent::Stop, Intent::Playback(PlaybackIntent::Stop)),
        (SystemEvent::Next, Intent::Playback(PlaybackIntent::Next)),
        (SystemEvent::Previous, Intent::Playback(PlaybackIntent::Previous)),
        (
            SystemEvent::Seek { forward: true },
            Intent::Playback(PlaybackIntent::SeekBy { delta_ms: 10_000 }),
        ),
        (
            SystemEvent::Seek { forward: false },
            Intent::Playback(PlaybackIntent::SeekBy { delta_ms: -10_000 }),
        ),
        (
            SystemEvent::SeekBy { delta_ms: -2_500 },
            Intent::Playback(PlaybackIntent::SeekBy { delta_ms: -2_500 }),
        ),
        (
            SystemEvent::SetPosition { ms: 45_000 },
            Intent::Playback(PlaybackIntent::SeekTo {
                ms: 45_000,
                play: 7,
                sequence: 0,
            }),
        ),
        (
            SystemEvent::SetVolume { value: 0.5 },
            Intent::Playback(PlaybackIntent::SetVolume { value: 0.5 }),
        ),
        (
            SystemEvent::SetVolume { value: 1.5 },
            Intent::Playback(PlaybackIntent::SetVolume { value: 1.0 }),
        ),
        (
            SystemEvent::SetShuffle { on: true },
            Intent::Queue(QueueIntent::SetShuffle {
                mode: ShuffleMode::Tracks,
            }),
        ),
        (
            SystemEvent::SetShuffle { on: false },
            Intent::Queue(QueueIntent::SetShuffle {
                mode: ShuffleMode::Off,
            }),
        ),
    ];

    for (event, intent) in cases {
        system.press(event.clone());
        let intents = engine.intents();
        assert_eq!(intents.last(), Some(&intent), "for {event:?}");
    }
    assert_eq!(system.volume(), Some(1.0));

    system.press(SystemEvent::Quit);
    assert_eq!(*lock(&shell), vec![ShellEvent::Raise, ShellEvent::Quit]);

    // The current play of the slice travels with a position from a media key.
    engine.set_playback(slice(
        PlayStatus::Playing,
        9,
        Some(track(1, "Night Drive", "Lumen", "Static Bloom", None)),
        2_000,
        0,
    ));
    rt.run_until_idle();
    system.press(SystemEvent::SetPosition { ms: 1_000 });
    let expected = Intent::Playback(PlaybackIntent::SeekTo {
        ms: 1_000,
        play: 9,
        sequence: 0,
    });
    let intents = engine.intents();
    assert_eq!(intents.last(), Some(&expected));

    // Shuffle from the queue slice reaches the system player (macOS has that command).
    engine.set_queue(QueueSlice {
        shuffle: ShuffleMode::Tracks,
        ..QueueSlice::default()
    });
    rt.run_until_idle();
    assert_eq!(system.shuffle(), Some(true));

    drop(controls);
}

#[test]
fn no_spam() {
    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    let system = FakeSystem::new();
    let song = || track(1, "Night Drive", "Lumen", "Static Bloom", None);

    engine.set_mono_ms(0);
    engine.set_playback(slice(PlayStatus::Playing, 1, Some(song()), 0, 0));

    let controls = start(&engine, &rt, &system, FakeCovers::default());
    rt.run_until_idle();
    assert_eq!(system.playback_calls(), 1);
    assert_eq!(system.playback(), Some(PlaybackState::Playing { position_ms: 0 }));

    // The slice moves four times a second; the system player is not told each time.
    for tick in 1..=8u64 {
        let now = tick * 250;
        let position = u32::try_from(now).expect("a tick fits in u32");
        engine.set_mono_ms(now);
        engine.set_playback(slice(PlayStatus::Playing, 1, Some(song()), position, now));
        rt.run_until_idle();
    }
    assert_eq!(system.playback_calls(), 1);
    assert_eq!(system.song_calls(), 1);
    assert_eq!(system.playback(), Some(PlaybackState::Playing { position_ms: 0 }));

    // A jump of more than a second is a seek, and is sent once.
    engine.set_mono_ms(2_250);
    engine.set_playback(slice(PlayStatus::Playing, 1, Some(song()), 90_000, 2_250));
    rt.run_until_idle();
    assert_eq!(system.playback_calls(), 2);
    assert_eq!(system.playback(), Some(PlaybackState::Playing { position_ms: 90_000 }));

    // Less than a second apart is not a seek.
    engine.set_playback(slice(PlayStatus::Playing, 1, Some(song()), 90_700, 2_250));
    rt.run_until_idle();
    assert_eq!(system.playback_calls(), 2);

    // Pause, play and a new song each send the position once.
    engine.set_mono_ms(2_500);
    engine.set_playback(slice(PlayStatus::Paused, 1, Some(song()), 91_000, 2_500));
    rt.run_until_idle();
    assert_eq!(system.playback_calls(), 3);
    assert_eq!(
        system.playback(),
        Some(PlaybackState::Paused { position_ms: 91_000 })
    );

    engine.set_playback(slice(PlayStatus::Playing, 1, Some(song()), 91_000, 2_500));
    rt.run_until_idle();
    assert_eq!(system.playback_calls(), 4);
    assert_eq!(
        system.playback(),
        Some(PlaybackState::Playing { position_ms: 91_000 })
    );

    engine.set_mono_ms(3_000);
    engine.set_playback(slice(
        PlayStatus::Playing,
        2,
        Some(track(2, "Low Tide", "Lumen", "Static Bloom", None)),
        0,
        3_000,
    ));
    rt.run_until_idle();
    assert_eq!(system.playback_calls(), 5);
    assert_eq!(system.playback(), Some(PlaybackState::Playing { position_ms: 0 }));

    // Dropping the handle stops the task and clears the system player.
    drop(controls);
    assert!(rt.tasks().is_empty());
    assert_eq!(system.song(), None);
    assert_eq!(system.playback(), Some(PlaybackState::Stopped));
    assert_eq!(system.playback_calls(), 6);
}

#[cfg(target_os = "windows")]
#[test]
fn windows_without_window_is_an_error() {
    use au_contracts::error::ErrorCode;

    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    let engine_api: Arc<dyn EngineApi> = Arc::clone(&engine);
    let runtime: Arc<dyn Runtime> = Arc::clone(&rt);
    let error = MediaControls::start(engine_api, runtime, None, FakeCovers::default())
        .err()
        .expect("starting without a window fails");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(rt.tasks().is_empty());
}
