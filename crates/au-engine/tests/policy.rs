//! Which version of a song plays, and in which quality.
#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::audio::MixPlan;
use au_contracts::engine::{
    EngineApi, Intent, ItemOrigin, PlayStatus, PlayTarget, PlaybackSlice, Quality, QueueEntry, QueueIntent, SettingKey,
    Start,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::platform::Network;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, ScanSink, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, TaskHandle};
use au_engine::policy::{PlayEnv, choose};
use au_engine::spine::{EngineCx, Filled, Library, Modules, Part};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FakeRuntime};

const SERVER: SourceId = SourceId(1);
const ORIGINAL: Quality = Quality::Original;
const K320: Quality = Quality::Kbps320;
const K256: Quality = Quality::Kbps256;
const K192: Quality = Quality::Kbps192;
const K128: Quality = Quality::Kbps128;
const K96: Quality = Quality::Kbps96;

// ---- made-up versions and environments ----------------------------------------------------------------------

fn version(id: i64, source: SourceId, availability: Availability, codec: Codec, kbps: Option<u32>) -> TrackVersion {
    TrackVersion {
        id: VersionId(id),
        source,
        item: format!("item-{id}"),
        title: "Test song".into(),
        album: None,
        format: AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: kbps,
        },
        size_bytes: None,
        availability,
        gain: ReplayGain::default(),
    }
}

fn local(id: i64) -> TrackVersion {
    version(id, SERVER, Availability::Local, Codec::Flac, None)
}

fn local_mp3(id: i64) -> TrackVersion {
    version(id, SERVER, Availability::Local, Codec::Mp3, Some(128))
}

fn downloaded(id: i64) -> TrackVersion {
    version(id, SERVER, Availability::Downloaded, Codec::Flac, None)
}

fn downloaded_mp3(id: i64) -> TrackVersion {
    version(id, SERVER, Availability::Downloaded, Codec::Mp3, Some(128))
}

fn flac(id: i64) -> TrackVersion {
    version(id, SERVER, Availability::Online, Codec::Flac, None)
}

fn from(source: i64, id: i64) -> TrackVersion {
    version(id, SourceId(source), Availability::Online, Codec::Flac, None)
}

fn mp3(id: i64, kbps: u32) -> TrackVersion {
    version(id, SERVER, Availability::Online, Codec::Mp3, Some(kbps))
}

fn opus(id: i64, kbps: u32) -> TrackVersion {
    version(id, SERVER, Availability::Online, Codec::Opus, Some(kbps))
}

fn aac(id: i64, kbps: u32) -> TrackVersion {
    version(id, SERVER, Availability::Online, Codec::Aac, Some(kbps))
}

fn vorbis(id: i64, kbps: u32) -> TrackVersion {
    version(id, SERVER, Availability::Online, Codec::Vorbis, Some(kbps))
}

fn heaac(id: i64, kbps: u32) -> TrackVersion {
    version(id, SERVER, Availability::Online, Codec::HeAac, Some(kbps))
}

fn mp3_unknown(id: i64) -> TrackVersion {
    version(id, SERVER, Availability::Online, Codec::Mp3, None)
}

fn missing(id: i64) -> TrackVersion {
    version(id, SERVER, Availability::Missing, Codec::Flac, None)
}

fn env() -> PlayEnv {
    PlayEnv {
        network: Network::Unmetered,
        prefer: None,
        wifi: ORIGINAL,
        metered: K192,
        offline_sources: Vec::new(),
    }
}

fn wifi(quality: Quality) -> PlayEnv {
    PlayEnv { wifi: quality, ..env() }
}

fn metered(quality: Quality) -> PlayEnv {
    PlayEnv {
        network: Network::Metered,
        metered: quality,
        ..env()
    }
}

fn offline() -> PlayEnv {
    PlayEnv {
        network: Network::Offline,
        ..env()
    }
}

fn offline_at(quality: Quality) -> PlayEnv {
    PlayEnv {
        network: Network::Offline,
        wifi: quality,
        metered: quality,
        ..env()
    }
}

fn pin(env: PlayEnv, id: i64) -> PlayEnv {
    PlayEnv {
        prefer: Some(VersionId(id)),
        ..env
    }
}

fn quiet(env: PlayEnv, source: i64) -> PlayEnv {
    PlayEnv {
        offline_sources: vec![SourceId(source)],
        ..env
    }
}

fn song(id: i64, versions: Vec<TrackVersion>) -> Track {
    Track {
        id: TrackId(id),
        title: format!("Song {id}"),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: "Nova Kei".into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 200_000,
        cover: None,
        versions,
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

// ---- the table ----------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
struct Want {
    version: i64,
    max_kbps: Option<u32>,
    accept: Vec<Codec>,
    transcoded: bool,
}

fn as_is(version: i64) -> Option<Want> {
    Some(Want {
        version,
        max_kbps: None,
        accept: Vec::new(),
        transcoded: false,
    })
}

fn capped(version: i64, kbps: u32) -> Option<Want> {
    Some(Want {
        version,
        max_kbps: Some(kbps),
        accept: vec![Codec::Opus, Codec::Mp3],
        transcoded: true,
    })
}

struct Row {
    name: &'static str,
    versions: Vec<TrackVersion>,
    env: PlayEnv,
    want: Option<Want>,
}

fn row(name: &'static str, versions: Vec<TrackVersion>, env: PlayEnv, want: Option<Want>) -> Row {
    Row {
        name,
        versions,
        env,
        want,
    }
}

#[test]
#[rustfmt::skip]
fn table_of_choices() {
    // Versions are best first, as the library gives them.
    let rows = vec![
        row("local FLAC plays untouched on wifi original", vec![local(1)], env(), as_is(1)),
        row("local MP3 plays untouched on wifi original", vec![local_mp3(1)], env(), as_is(1)),
        row("local FLAC stays untouched on metered 96", vec![local(1)], metered(K96), as_is(1)),
        row("local MP3 stays untouched on metered 96", vec![local_mp3(1)], metered(K96), as_is(1)),
        row("downloaded FLAC plays untouched on wifi original", vec![downloaded(1)], env(), as_is(1)),
        row("downloaded FLAC stays untouched on metered 96", vec![downloaded(1)], metered(K96), as_is(1)),
        row("downloaded MP3 stays untouched on metered 96", vec![downloaded_mp3(1)], metered(K96), as_is(1)),
        row("local MP3 beats a lossless server on wifi", vec![local_mp3(1), flac(2)], env(), as_is(1)),
        row("downloaded MP3 beats a lossless server", vec![downloaded_mp3(1), flac(2)], env(), as_is(1)),
        row("local FLAC beats a lossless server on metered 96", vec![local(1), flac(2)], metered(K96), as_is(1)),
        row("local file plays on a quiet source", vec![local(1), from(2, 2)], quiet(env(), 1), as_is(1)),
        row("downloaded file plays on a quiet source", vec![downloaded(1), from(2, 2)], quiet(env(), 1), as_is(1)),
        row("local file plays when offline", vec![local(1), flac(2)], offline(), as_is(1)),
        row("local MP3 stays untouched offline at metered 96", vec![local_mp3(1), flac(2)], offline_at(K96), as_is(1)),
        row("downloaded file plays when offline", vec![downloaded(1), flac(2)], offline(), as_is(1)),
        row("lossless server plays original on wifi original", vec![flac(1)], env(), as_is(1)),
        row("lossless server is capped to 320 on wifi", vec![flac(1)], wifi(K320), capped(1, 320)),
        row("lossless server is capped to 256 on wifi", vec![flac(1)], wifi(K256), capped(1, 256)),
        row("lossless server is capped to 192 on wifi", vec![flac(1)], wifi(K192), capped(1, 192)),
        row("lossless server is capped to 128 on wifi", vec![flac(1)], wifi(K128), capped(1, 128)),
        row("lossless server is capped to 96 on wifi", vec![flac(1)], wifi(K96), capped(1, 96)),
        row("lossless server is capped to 320 on metered", vec![flac(1)], metered(K320), capped(1, 320)),
        row("lossless server is capped to 256 on metered", vec![flac(1)], metered(K256), capped(1, 256)),
        row("lossless server is capped to 192 on metered", vec![flac(1)], metered(K192), capped(1, 192)),
        row("lossless server is capped to 128 on metered", vec![flac(1)], metered(K128), capped(1, 128)),
        row("lossless server is capped to 96 on metered", vec![flac(1)], metered(K96), capped(1, 96)),
        row("lossless server stays original on metered original", vec![flac(1)], metered(ORIGINAL), as_is(1)),
        row("MP3 320 plays original on wifi original", vec![mp3(1, 320)], env(), as_is(1)),
        row("MP3 320 stays original at metered 320", vec![mp3(1, 320)], metered(K320), as_is(1)),
        row("MP3 320 is capped to 256 on metered", vec![mp3(1, 320)], metered(K256), capped(1, 256)),
        row("MP3 320 is capped to 192 on metered", vec![mp3(1, 320)], metered(K192), capped(1, 192)),
        row("MP3 256 stays original under metered 320", vec![mp3(1, 256)], metered(K320), as_is(1)),
        row("MP3 192 stays original at metered 192", vec![mp3(1, 192)], metered(K192), as_is(1)),
        row("MP3 128 is never raised to metered 192", vec![mp3(1, 128)], metered(K192), as_is(1)),
        row("MP3 128 is never raised to metered 320", vec![mp3(1, 128)], metered(K320), as_is(1)),
        row("MP3 128 is never raised to wifi 192", vec![mp3(1, 128)], wifi(K192), as_is(1)),
        row("MP3 128 stays original at metered 128", vec![mp3(1, 128)], metered(K128), as_is(1)),
        row("MP3 128 is capped to 96 on metered", vec![mp3(1, 128)], metered(K96), capped(1, 96)),
        row("MP3 96 stays original under metered 128", vec![mp3(1, 96)], metered(K128), as_is(1)),
        row("Opus 160 stays original under metered 192", vec![opus(1, 160)], metered(K192), as_is(1)),
        row("Opus 192 stays original at metered 192", vec![opus(1, 192)], metered(K192), as_is(1)),
        row("Opus 256 is capped to 192 on metered", vec![opus(1, 256)], metered(K192), capped(1, 192)),
        row("AAC 256 is capped to 192 on metered", vec![aac(1, 256)], metered(K192), capped(1, 192)),
        row("Vorbis 160 is capped to 128 on metered", vec![vorbis(1, 160)], metered(K128), capped(1, 128)),
        row("HE-AAC 64 stays original under metered 96", vec![heaac(1, 64)], metered(K96), as_is(1)),
        row("lossy with unknown bitrate stays original at 96", vec![mp3_unknown(1)], metered(K96), as_is(1)),
        row("best lossless is capped over a lower MP3", vec![flac(1), mp3(2, 128)], metered(K192), capped(1, 192)),
        row("two lossless servers pick the first on wifi", vec![flac(1), flac(2)], env(), as_is(1)),
        row("offline has nothing to play from a server", vec![flac(1)], offline(), None),
        row("offline cannot play an MP3 server either", vec![mp3(1, 320)], offline(), None),
        row("offline with no versions cannot play", vec![], offline(), None),
        row("only missing versions cannot play", vec![missing(1), missing(2)], env(), None),
        row("missing version is skipped for the next one", vec![flac(2), missing(1)], env(), as_is(2)),
        row("quiet online source is skipped for the next", vec![from(1, 1), from(2, 2)], quiet(env(), 1), as_is(2)),
        row("all quiet online sources cannot play", vec![from(1, 1)], quiet(env(), 1), None),
        row("pinned server version beats the local copy", vec![local_mp3(1), flac(2)], pin(env(), 2), as_is(2)),
        row("pinned lossless is capped on metered 192", vec![local(1), flac(2)], pin(metered(K192), 2), capped(2, 192)),
        row("pinned lossy is not upscaled at 192", vec![local(1), mp3(2, 128)], pin(metered(K192), 2), as_is(2)),
        row("pinned local stays as is at metered 96", vec![local_mp3(1), flac(2)], pin(metered(K96), 1), as_is(1)),
        row("pinned lossy beats lossless on wifi original", vec![flac(1), mp3(2, 320)], pin(env(), 2), as_is(2)),
        row("pinned quiet source falls back", vec![from(2, 2), from(1, 1)], pin(quiet(env(), 1), 1), as_is(2)),
        row("pinned online falls back to local offline", vec![local(1), flac(2)], pin(offline(), 2), as_is(1)),
        row("pinned missing version falls back to the next", vec![flac(2), missing(1)], pin(env(), 1), as_is(2)),
        row("pinned version that is gone falls back", vec![flac(2)], pin(env(), 99), as_is(2)),
        row("pinned missing alone cannot play", vec![missing(1)], pin(env(), 1), None),
    ];
    assert!(rows.len() >= 30, "the table covers at least 30 cases");
    for row in rows {
        let got = choose(&song(1, row.versions), &row.env);
        if let Some(choice) = &got {
            assert_eq!(choice.request.start_ms, 0, "{}: starts at the beginning", row.name);
        }
        let got = got.map(|choice| Want {
            version: choice.version.0,
            max_kbps: choice.request.max_kbps,
            accept: choice.request.accept,
            transcoded: choice.transcoded,
        });
        assert_eq!(got, row.want, "{}", row.name);
    }
}

// ---- the rules on their own ---------------------------------------------------------------------------------

fn original() -> StreamRequest {
    StreamRequest {
        max_kbps: None,
        accept: Vec::new(),
        start_ms: 0,
    }
}

#[test]
fn local_beats_everything() {
    let track = song(1, vec![local_mp3(1), flac(2)]);
    let choice = choose(&track, &env()).expect("the local copy plays");
    assert_eq!(choice.version, VersionId(1));
    assert_eq!(choice.request, original());
    assert!(!choice.transcoded, "a local copy is not transcoded");

    // Even when Wi-Fi asks for a lossy cap, the local file is what it is.
    let choice = choose(&track, &wifi(K320)).expect("the local copy plays");
    assert_eq!(choice.version, VersionId(1));
    assert_eq!(choice.request, original());
    assert!(!choice.transcoded);

    // A downloaded copy is just as local.
    let track = song(1, vec![downloaded_mp3(1), flac(2)]);
    let choice = choose(&track, &env()).expect("the downloaded copy plays");
    assert_eq!(choice.version, VersionId(1));
    assert_eq!(choice.request, original());

    // Pinning the server version wins over the local copy.
    let choice = choose(&track, &pin(env(), 2)).expect("the pinned version plays");
    assert_eq!(choice.version, VersionId(2));
    assert_eq!(choice.request, original());
    assert!(!choice.transcoded);
}

#[test]
fn metered_caps_only_streams() {
    for version in [local(1), local_mp3(1), downloaded(1), downloaded_mp3(1)] {
        let choice = choose(&song(1, vec![version]), &metered(K96)).expect("a copy on this device plays");
        assert_eq!(choice.request, original(), "a copy on this device is not capped");
        assert!(!choice.transcoded, "a copy on this device is not transcoded");
    }

    let stream = song(1, vec![flac(1)]);
    let choice = choose(&stream, &metered(K96)).expect("a stream plays");
    assert_eq!(choice.request.max_kbps, Some(96));
    assert_eq!(choice.request.accept, vec![Codec::Opus, Codec::Mp3]);
    assert!(choice.transcoded);

    // Metered with Original is no cap either.
    let choice = choose(&stream, &metered(ORIGINAL)).expect("a stream plays");
    assert_eq!(choice.request, original());
    assert!(!choice.transcoded);

    // A pinned local copy stays untouched; a pinned stream is capped.
    let mixed = song(1, vec![local_mp3(1), flac(2)]);
    let choice = choose(&mixed, &metered(K96)).expect("the local copy plays");
    assert_eq!(choice.version, VersionId(1));
    assert_eq!(choice.request, original());
    assert!(!choice.transcoded);
    let choice = choose(&mixed, &pin(metered(K96), 2)).expect("the pinned stream plays");
    assert_eq!(choice.version, VersionId(2));
    assert_eq!(choice.request.max_kbps, Some(96));
    assert!(choice.transcoded);
}

#[test]
fn no_upscaling() {
    let mp3_128 = song(1, vec![mp3(1, 128)]);
    for env in [wifi(K192), wifi(K320), metered(K192), metered(K256), metered(K320)] {
        let choice = choose(&mp3_128, &env).expect("the MP3 plays");
        assert_eq!(choice.version, VersionId(1));
        assert_eq!(choice.request.max_kbps, None, "never ask for more than 128 kbps");
        assert!(choice.request.accept.is_empty());
        assert!(!choice.transcoded);
    }

    // A cap equal to its bit rate changes nothing.
    let choice = choose(&mp3_128, &metered(K128)).expect("the MP3 plays");
    assert_eq!(choice.request, original());
    assert!(!choice.transcoded);

    // A lower cap does make it smaller.
    let choice = choose(&mp3_128, &metered(K96)).expect("the MP3 plays");
    assert_eq!(choice.request.max_kbps, Some(96));
    assert_eq!(choice.request.accept, vec![Codec::Opus, Codec::Mp3]);
    assert!(choice.transcoded);

    // Without a bit rate there is no way to know whether a cap would raise it, so it is left alone.
    let unknown = song(1, vec![mp3_unknown(1)]);
    for env in [wifi(K128), metered(K96)] {
        let choice = choose(&unknown, &env).expect("the MP3 plays");
        assert_eq!(choice.request, original());
        assert!(!choice.transcoded);
    }
}

// ---- the whole engine: network changes mid-song -------------------------------------------------------------

type Requests = Arc<Mutex<Vec<(String, StreamRequest)>>>;

struct Shelf {
    songs: BTreeMap<TrackId, Track>,
}

impl Library for Shelf {
    fn expand(&self, what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> {
        let entries = match what {
            PlayTarget::Tracks(ids) => ids
                .iter()
                .filter_map(|id| self.songs.get(id))
                .map(|song| QueueEntry {
                    track: song.id,
                    album: None,
                    artist: None,
                    duration_ms: song.duration_ms,
                    origin: ItemOrigin::Context,
                    rating: None,
                    last_played_at: None,
                })
                .collect(),
            _ => Vec::new(),
        };
        Box::pin(async move { Ok(entries) })
    }

    fn track(&self, id: TrackId) -> BoxFut<'_, Result<Track, CoreError>> {
        let found = self
            .songs
            .get(&id)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "no such song"));
        Box::pin(async move { found })
    }
}

fn unsupported<'a, T: 'a>() -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not used")) })
}

struct Provider {
    requests: Requests,
}

impl MediaProvider for Provider {
    fn source(&self) -> SourceId {
        SERVER
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Subsonic
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::empty()
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        unsupported()
    }

    fn scan<'a>(&'a self, _: Option<SyncCursor>, _: &'a mut dyn ScanSink) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        unsupported()
    }

    fn resolve<'a>(&'a self, item: &'a str, request: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        self.requests.lock().unwrap().push((item.to_owned(), request.clone()));
        let path = item.to_owned();
        Box::pin(async move { Ok(StreamSource::File { path }) })
    }
}

struct Parts {
    shelf: Arc<Shelf>,
}

impl Modules for Parts {
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        match cx.part() {
            Part::System | Part::Policy | Part::Playback => Filled.start(cx),
            _ => None,
        }
    }

    fn library(&self, _: &EngineCx) -> Arc<dyn Library> {
        self.shelf.clone()
    }

    fn plan<'a>(&'a self, _: &'a EngineCx, _: &'a Track, _: &'a Track) -> BoxFut<'a, Option<MixPlan>> {
        Box::pin(async { None })
    }

    fn local<'a>(&'a self, _: &'a EngineCx, _: VersionId) -> BoxFut<'a, Option<StreamSource>> {
        Box::pin(async { None })
    }

    fn more<'a>(&'a self, _: &'a EngineCx, _: &'a [TrackId]) -> BoxFut<'a, Vec<TrackId>> {
        Box::pin(async { Vec::new() })
    }
}

struct Rig {
    rt: Arc<FakeRuntime>,
    platform: Arc<FakePlatform>,
    audio: Arc<FakeAudio>,
    engine: Engine,
    requests: Requests,
}

impl Rig {
    fn new() -> Self {
        let rt = FakeRuntime::new();
        let platform = FakePlatform::new();
        let audio = FakeAudio::new(rt.clone());
        let requests: Requests = Arc::default();
        let songs = BTreeMap::from([
            (TrackId(1), song(1, vec![flac(11)])),
            (TrackId(2), song(2, vec![flac(12)])),
        ]);
        let builder = EngineBuilder {
            rt: rt.clone(),
            platform: platform.clone(),
            files: FakeFiles::new(),
            db: None,
            net: None,
            audio: audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        };
        let engine = builder.build_with(Parts {
            shelf: Arc::new(Shelf { songs }),
        });
        engine.cx(Part::Policy).providers.put(Arc::new(Provider {
            requests: requests.clone(),
        }));
        rt.run_until_idle();
        Self {
            rt,
            platform,
            audio,
            engine,
            requests,
        }
    }

    fn play(&self, songs: &[i64]) {
        self.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(songs.iter().copied().map(TrackId).collect()),
            start: Start::First,
            shuffle: None,
        }));
        self.rest();
    }

    fn rest(&self) {
        self.rt.run_until_idle();
    }

    fn now(&self) -> Arc<PlaybackSlice> {
        self.engine.slices().playback.borrow().clone()
    }

    fn set_setting(&self, key: SettingKey, value: serde_json::Value) {
        self.engine.cx(Part::Policy).slices.settings.update(|settings| {
            let mut values = (*settings.values).clone();
            values.insert(key.clone(), value);
            settings.values = Arc::new(values);
        });
    }

    fn set_quality(&self, key: SettingKey, quality: Quality) {
        let value = serde_json::to_value(quality).expect("quality serializes");
        self.set_setting(key, value);
    }

    fn finish(&self) {
        self.audio.finish_current();
        self.rest();
    }
}

#[test]
fn network_change_mid_song() {
    let rig = Rig::new();
    rig.play(&[1, 2]);
    let start = rig.now();
    assert_eq!(start.status, PlayStatus::Playing);
    assert_eq!(start.track.as_ref().map(|track| track.id), Some(TrackId(1)));
    assert_eq!(start.version, Some(VersionId(11)));
    assert!(!start.transcoded);
    assert_eq!(
        rig.requests
            .lock()
            .unwrap()
            .iter()
            .map(|(item, _)| item.as_str())
            .collect::<Vec<_>>(),
        ["item-11", "item-12"]
    );
    let calls_before = rig.audio.calls().len();

    rig.platform.set_network(Network::Metered);
    rig.rest();

    let now = rig.now();
    assert_eq!(now.status, PlayStatus::Playing, "the current song keeps playing");
    assert_eq!(now.play, start.play, "the same play goes on");
    assert_eq!(now.track.as_ref().map(|track| track.id), Some(TrackId(1)));
    assert_eq!(now.version, Some(VersionId(11)));
    assert!(!now.transcoded, "the current stream is not changed");
    let calls = rig.audio.calls();
    let since = &calls[calls_before..];
    assert!(
        !since
            .iter()
            .any(|call| matches!(call, AudioCall::Load { .. } | AudioCall::Stop)),
        "the current stream is not loaded again: {since:?}"
    );

    let requests = rig.requests.lock().unwrap().clone();
    assert_eq!(
        requests.iter().filter(|(item, _)| item == "item-11").count(),
        1,
        "the current song is not resolved again"
    );
    let (item, request) = requests.last().expect("the next song is looked at again");
    assert_eq!(item, "item-12");
    assert_eq!(request.max_kbps, Some(192));
    assert_eq!(request.accept, vec![Codec::Opus, Codec::Mp3]);

    rig.finish();
    let next = rig.now();
    assert_eq!(next.status, PlayStatus::Playing);
    assert_eq!(next.track.as_ref().map(|track| track.id), Some(TrackId(2)));
    assert_eq!(next.version, Some(VersionId(12)));
    assert!(next.transcoded, "the next song plays with the metered cap");
}

#[test]
fn settings_only_look_again_when_the_choice_can_change() {
    let rig = Rig::new();
    rig.play(&[1, 2]);
    rig.platform.set_network(Network::Metered);
    rig.rest();
    let calls_before = rig.audio.calls().len();
    let requests_before = rig.requests.lock().unwrap().len();

    rig.set_setting(SettingKey::PlaybackAutoplay, serde_json::json!(true));
    rig.rest();
    rig.set_quality(SettingKey::PlaybackQualityWifi, Quality::Kbps96);
    rig.rest();
    assert_eq!(
        rig.audio.calls().len(),
        calls_before,
        "unrelated settings change no preload"
    );
    assert_eq!(
        rig.requests.lock().unwrap().len(),
        requests_before,
        "unrelated settings ask nobody"
    );

    rig.set_quality(SettingKey::PlaybackQualityMetered, Quality::Kbps96);
    rig.rest();
    let requests = rig.requests.lock().unwrap().clone();
    let (item, request) = requests.last().expect("the next song is looked at again");
    assert_eq!(item, "item-12");
    assert_eq!(request.max_kbps, Some(96));
    assert_eq!(request.accept, vec![Codec::Opus, Codec::Mp3]);
    let now = rig.now();
    assert_eq!(now.track.as_ref().map(|track| track.id), Some(TrackId(1)));
    assert!(!now.transcoded);
}
