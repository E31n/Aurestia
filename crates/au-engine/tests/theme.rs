//! Colours that follow the album.
#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::{
    EngineApi, Intent, ItemOrigin, PlayStatus, QueueItem, SettingKey, SettingsIntent, ThemeIntent, ThemeSlice,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Accent;
use au_contracts::ids::{CoverId, SourceId, TrackId};
use au_contracts::model::{Track, TrackState, Trim};
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, ScanSink, SourceConfig, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_contracts::theme::{Rgba, ThemeMode, ThemeTokens};
use au_engine::spine::Part;
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::media::MediaRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime};
use au_theme::palette::{BRAND_SEED, Rgb};
use au_theme::tokens::{NEUTRAL_SEED, ResolvedMode, tokens};
use serde_json::json;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn brand_tokens(mode: ResolvedMode, contrast: u8) -> ThemeTokens {
    tokens(BRAND_SEED, mode, contrast)
}

fn track(id: i64, cover: Option<CoverId>) -> Track {
    Track {
        id: TrackId(id),
        title: format!("Song {id}"),
        artists: Vec::new(),
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 200_000,
        cover,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn item(ordinal: u32, cover: Option<CoverId>) -> QueueItem {
    QueueItem {
        ordinal,
        track: TrackId(i64::from(ordinal)),
        title: format!("Song {ordinal}"),
        artist: "Test Artist".into(),
        cover,
        duration_ms: 200_000,
        origin: ItemOrigin::Context,
    }
}

fn theme(engine: &Engine) -> ThemeSlice {
    (**engine.slices().theme.borrow()).clone()
}

fn play(kit: &Kit, engine: &Engine, song: Option<Track>) {
    engine.cx(Part::Playback).slices.playback.update(|slice| {
        slice.play += 1;
        slice.status = if song.is_some() {
            PlayStatus::Playing
        } else {
            PlayStatus::Idle
        };
        slice.track = song;
    });
    kit.rt.run_until_idle();
}

fn dispatch(kit: &Kit, engine: &Engine, intent: Intent) {
    engine.dispatch(intent);
    kit.rt.run_until_idle();
}

#[derive(Default)]
struct CoverStore {
    images: BTreeMap<String, (Vec<u8>, u64)>,
    calls: Vec<(String, u32)>,
}

struct TestProvider {
    source: SourceId,
    clock: Arc<FakeRuntime>,
    store: Arc<Mutex<CoverStore>>,
}

fn not_used<'a, T: 'a>() -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not used")) })
}

impl MediaProvider for TestProvider {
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

    fn cover<'a>(&'a self, key: &'a str, px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        let (bytes, delay) = {
            let mut store = lock(&self.store);
            store.calls.push((key.to_owned(), px));
            let Some((bytes, delay)) = store.images.get(key) else {
                return Box::pin(async { Err(CoreError::new(ErrorCode::NotFound, "no such test cover")) });
            };
            (bytes.clone(), *delay)
        };
        let clock = self.clock.clone();
        Box::pin(async move {
            if delay > 0 {
                clock.sleep_ms(delay).await;
            }
            Ok(bytes)
        })
    }
}

struct Kit {
    rt: Arc<FakeRuntime>,
    platform: Arc<FakePlatform>,
    files: Arc<FakeFiles>,
    audio: Arc<FakeAudio>,
    db: Db,
    source: SourceId,
    store: Arc<Mutex<CoverStore>>,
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
        let config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: "Covers".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: json!({}),
        };
        let source = rt.block_on(SourceRepo::new(db.clone()).add(config, 0)).unwrap();
        Self {
            rt,
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            audio,
            db,
            source,
            store: Arc::new(Mutex::new(CoverStore::default())),
        }
    }

    fn engine(&self) -> Engine {
        let engine = EngineBuilder {
            rt: self.rt.clone(),
            platform: self.platform.clone(),
            files: self.files.clone(),
            db: Some(self.db.clone()),
            net: None,
            audio: self.audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
        .build();
        engine.cx(Part::Theme).providers.put(Arc::new(TestProvider {
            source: self.source,
            clock: self.rt.clone(),
            store: self.store.clone(),
        }));
        self.rt.block_on(engine.ready());
        engine
    }

    fn cover(&self, key: &str, rgba: [u8; 4], delay_ms: u64) -> CoverId {
        let id = self
            .rt
            .block_on(MediaRepo::new(self.db.clone()).ensure_cover(self.source, key))
            .unwrap();
        lock(&self.store).images.insert(key.into(), (solid_png(rgba), delay_ms));
        id
    }

    fn calls(&self, key: &str) -> usize {
        lock(&self.store).calls.iter().filter(|(name, _)| name == key).count()
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    crc ^ 0xffff_ffff
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(kind: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&out[start..]).to_be_bytes());
}

/// A 1 × 1 solid RGBA picture, with an uncompressed zlib stream.
fn solid_png(rgba: [u8; 4]) -> Vec<u8> {
    let raw = [0, rgba[0], rgba[1], rgba[2], rgba[3]];
    let mut zlib = vec![0x78, 0x01, 0x01];
    let len = u16::try_from(raw.len()).unwrap();
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png_chunk(b"IHDR", &ihdr, &mut png);
    png_chunk(b"IDAT", &zlib, &mut png);
    png_chunk(b"IEND", &[], &mut png);
    png
}

#[test]
fn theme_changes_once_per_album() {
    let kit = Kit::new();
    let red = kit.cover("red", [220, 40, 40, 255], 0);
    let blue = kit.cover("blue", [40, 80, 220, 255], 0);
    let engine = kit.engine();
    let mut watch = engine.slices().theme.clone();
    let _ = watch.borrow_and_update();

    play(&kit, &engine, Some(track(1, Some(red))));
    assert!(watch.has_changed().unwrap());
    let first = watch.borrow_and_update().clone();
    assert_eq!(first.backdrop, Some(red));
    assert_ne!(*first.tokens, brand_tokens(ResolvedMode::Dark, 0));

    // Another song of the same album has the same cover: nothing flickers.
    play(&kit, &engine, Some(track(2, Some(red))));
    assert!(!watch.has_changed().unwrap(), "the same album changed the theme");

    // A new album changes the tokens and the backdrop together, in one update.
    play(&kit, &engine, Some(track(3, Some(blue))));
    assert!(watch.has_changed().unwrap());
    let second = watch.borrow_and_update().clone();
    assert_eq!(second.backdrop, Some(blue));
    assert_ne!(*second.tokens, *first.tokens);
    assert!(
        !watch.has_changed().unwrap(),
        "the theme went out in more than one update"
    );
}

#[test]
fn next_song_is_prepared() {
    let kit = Kit::new();
    let first = kit.cover("first", [220, 40, 40, 255], 0);
    let next = kit.cover("next", [40, 80, 220, 255], 600);
    let engine = kit.engine();
    play(&kit, &engine, Some(track(1, Some(first))));
    let shown = theme(&engine);
    assert_eq!(shown.backdrop, Some(first));

    engine.cx(Part::Playback).slices.queue.update(|queue| {
        queue.next = vec![item(2, Some(next))];
    });
    kit.rt.run_until_idle();
    assert_eq!(
        kit.calls("next"),
        1,
        "the next cover is worked out as soon as it is known"
    );
    assert_eq!(
        theme(&engine).backdrop,
        Some(first),
        "the playing colours stay meanwhile"
    );

    kit.rt.advance_ms(600);
    let calls = kit.calls("next");
    let now = kit.rt.mono_ms();
    play(&kit, &engine, Some(track(2, Some(next))));
    let prepared = theme(&engine);
    assert_eq!(prepared.backdrop, Some(next));
    assert_ne!(*prepared.tokens, *shown.tokens);
    assert_eq!(kit.calls("next"), calls, "the next song waited for no cover");
    assert_eq!(kit.rt.mono_ms(), now);
}

#[test]
fn playing_retries_a_failed_queue_prefetch_and_updates_the_accent() {
    let kit = Kit::new();
    let id = kit.cover("recover", [80, 190, 50, 255], 0);
    let image = lock(&kit.store).images.remove("recover").unwrap();
    let engine = kit.engine();
    engine.cx(Part::Playback).slices.queue.update(|queue| {
        queue.next = vec![item(1, Some(id))];
    });
    kit.rt.run_until_idle();
    assert_eq!(kit.calls("recover"), 1);
    lock(&kit.store).images.insert("recover".into(), image);
    play(&kit, &engine, Some(track(1, Some(id))));
    assert_eq!(theme(&engine).backdrop, Some(id));
    assert_ne!(*theme(&engine).tokens, brand_tokens(ResolvedMode::Dark, 0));
    assert_eq!(kit.calls("recover"), 2);
    play(&kit, &engine, Some(track(2, Some(id))));
    assert_eq!(kit.calls("recover"), 2);
}

#[test]
fn late_answer_is_dropped() {
    let kit = Kit::new();
    let slow = kit.cover("slow", [220, 40, 40, 255], 1_000);
    let fast = kit.cover("fast", [40, 80, 220, 255], 0);
    let engine = kit.engine();
    play(&kit, &engine, Some(track(1, Some(fast))));
    let fast_theme = theme(&engine);
    assert_eq!(fast_theme.backdrop, Some(fast));

    play(&kit, &engine, Some(track(2, Some(slow))));
    assert_eq!(kit.calls("slow"), 1);
    assert_eq!(
        theme(&engine).backdrop,
        Some(fast),
        "the old colours stay until the answer is there"
    );

    // The song is no longer playing when its colours are ready.
    play(&kit, &engine, Some(track(3, Some(fast))));
    kit.rt.advance_ms(1_000);
    let after = theme(&engine);
    assert_eq!(after.backdrop, Some(fast), "a late answer never appears");
    assert_eq!(after.tokens, fast_theme.tokens);

    // It was kept for later, not thrown away.
    play(&kit, &engine, Some(track(4, Some(slow))));
    let later = theme(&engine);
    assert_eq!(later.backdrop, Some(slow));
    assert_ne!(*later.tokens, *fast_theme.tokens);
}

#[test]
fn neutral_stays_neutral() {
    let kit = Kit::new();
    let first = kit.cover("one", [220, 40, 40, 255], 0);
    let second = kit.cover("two", [40, 80, 220, 255], 0);
    let engine = kit.engine();
    dispatch(
        &kit,
        &engine,
        Intent::Theme(ThemeIntent::SetAccent {
            accent: Accent::Neutral,
        }),
    );
    let neutral = tokens(NEUTRAL_SEED, ResolvedMode::Dark, 0);
    let slice = theme(&engine);
    assert_eq!(slice.accent, Accent::Neutral);
    assert_eq!(*slice.tokens, neutral);

    play(&kit, &engine, Some(track(1, Some(first))));
    let on_first = theme(&engine);
    assert_eq!(on_first.backdrop, Some(first));
    assert_eq!(*on_first.tokens, neutral);

    play(&kit, &engine, Some(track(2, Some(second))));
    let on_second = theme(&engine);
    assert_eq!(on_second.backdrop, Some(second));
    assert_eq!(*on_second.tokens, neutral);

    let fixed = Rgba(0x33_66_99_ff);
    dispatch(
        &kit,
        &engine,
        Intent::Theme(ThemeIntent::SetAccent {
            accent: Accent::Fixed { color: fixed },
        }),
    );
    let fixed_tokens = tokens(Rgb::from_u32(fixed.0 >> 8), ResolvedMode::Dark, 0);
    let fixed_slice = theme(&engine);
    assert_eq!(*fixed_slice.tokens, fixed_tokens);
    assert_eq!(fixed_slice.backdrop, Some(second));

    play(&kit, &engine, Some(track(3, Some(first))));
    let on_first_again = theme(&engine);
    assert_eq!(on_first_again.backdrop, Some(first));
    assert_eq!(*on_first_again.tokens, fixed_tokens);
}

#[test]
fn system_mode_follows_the_system() {
    let kit = Kit::new();
    let engine = kit.engine();
    let initial = theme(&engine);
    assert_eq!(initial.mode, ThemeMode::System);
    assert_eq!(initial.backdrop, None);
    assert_eq!(*initial.tokens, brand_tokens(ResolvedMode::Dark, 0));

    dispatch(&kit, &engine, Intent::Theme(ThemeIntent::SystemLooks { dark: false }));
    let day = theme(&engine);
    assert_eq!(day.mode, ThemeMode::System);
    assert_eq!(*day.tokens, brand_tokens(ResolvedMode::Light, 0));
    dispatch(&kit, &engine, Intent::Theme(ThemeIntent::SystemLooks { dark: true }));
    assert_eq!(*theme(&engine).tokens, brand_tokens(ResolvedMode::Dark, 0));

    // A choice of the user wins while the app runs.
    dispatch(
        &kit,
        &engine,
        Intent::Theme(ThemeIntent::SetMode { mode: ThemeMode::Light }),
    );
    let light = theme(&engine);
    assert_eq!(light.mode, ThemeMode::Light);
    assert_eq!(*light.tokens, brand_tokens(ResolvedMode::Light, 0));

    // The settings module can change it too, as the settings screen does.
    dispatch(
        &kit,
        &engine,
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::ThemeMode,
            value: json!("amoled"),
        }),
    );
    let amoled = theme(&engine);
    assert_eq!(amoled.mode, ThemeMode::Amoled);
    assert_eq!(*amoled.tokens, brand_tokens(ResolvedMode::Amoled, 0));

    dispatch(
        &kit,
        &engine,
        Intent::Theme(ThemeIntent::SetMode {
            mode: ThemeMode::System,
        }),
    );
    let back = theme(&engine);
    assert_eq!(back.mode, ThemeMode::System);
    assert_eq!(*back.tokens, brand_tokens(ResolvedMode::Dark, 0));
}

#[test]
fn no_cover_is_calm() {
    let kit = Kit::new();
    let cover = kit.cover("art", [220, 40, 40, 255], 0);
    let engine = kit.engine();
    let brand = brand_tokens(ResolvedMode::Dark, 0);
    assert_eq!(*theme(&engine).tokens, brand);
    assert_eq!(theme(&engine).backdrop, None);

    play(&kit, &engine, Some(track(1, Some(cover))));
    let with_cover = theme(&engine);
    assert_eq!(with_cover.backdrop, Some(cover));
    assert_ne!(*with_cover.tokens, brand);

    let mut watch = engine.slices().theme.clone();
    let _ = watch.borrow_and_update();
    play(&kit, &engine, Some(track(2, None)));
    assert!(watch.has_changed().unwrap());
    let calm = watch.borrow_and_update().clone();
    assert_eq!(calm.backdrop, None);
    assert_eq!(*calm.tokens, brand);
    assert!(!watch.has_changed().unwrap());

    // Nothing playing keeps the colours that were there.
    play(&kit, &engine, Some(track(3, Some(cover))));
    let last = theme(&engine);
    assert_eq!(last.backdrop, Some(cover));
    let _ = watch.borrow_and_update();
    play(&kit, &engine, None);
    assert!(!watch.has_changed().unwrap());
    let stopped = theme(&engine);
    assert_eq!(stopped.backdrop, last.backdrop);
    assert_eq!(stopped.tokens, last.tokens);
}

#[test]
fn choices_survive_a_restart() {
    let kit = Kit::new();
    let engine = kit.engine();
    let fixed = Rgba(0x44_88_cc_ff);
    for intent in [
        ThemeIntent::SetMode { mode: ThemeMode::Light },
        ThemeIntent::SetAccent {
            accent: Accent::Fixed { color: fixed },
        },
        ThemeIntent::SetContrast { percent: 35 },
        ThemeIntent::SetReduceMotion { on: Some(true) },
    ] {
        dispatch(&kit, &engine, Intent::Theme(intent));
    }
    let chosen = theme(&engine);
    assert_eq!(chosen.mode, ThemeMode::Light);
    assert_eq!(chosen.accent, Accent::Fixed { color: fixed });
    assert_eq!(chosen.contrast, 35);
    assert!(chosen.reduce_motion);
    let expected = tokens(Rgb::from_u32(fixed.0 >> 8), ResolvedMode::Light, 35);
    assert_eq!(*chosen.tokens, expected);
    kit.rt.block_on(engine.shutdown());
    drop(engine);

    let restarted = kit.engine();
    let again = theme(&restarted);
    assert_eq!(again.mode, ThemeMode::Light);
    assert_eq!(again.accent, Accent::Fixed { color: fixed });
    assert_eq!(again.contrast, 35);
    assert!(again.reduce_motion);
    assert_eq!(*again.tokens, expected);
    assert_eq!(again.backdrop, None);
}
