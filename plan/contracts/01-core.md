# 01 · Core types

## Ids

- `TrackId`, `AlbumId`, `ArtistId`, `PlaylistId`, `SourceId`, `QueueId`, `VersionId`, `BookmarkId`, `CoverId`, `PresetId`, `EqProfileId`: newtypes over `i64` (SQLite rowid). `Copy`, `Ord`, `#[serde(transparent)]`.
- `WidgetId(String)`: reverse-domain, e.g. `dev.example.clock`.
- `UnixMs = i64`, always UTC.
- Local ids never leave the device. Cross-device features use `MatchKey` (below).

## Model

```rust
pub struct Track {
    pub id: TrackId, pub title: String,
    pub artists: Vec<ArtistRef>,        // display order, never empty
    pub album: Option<AlbumRef>,        // display album; full membership is in album_tracks
    pub disc_no: Option<u16>, pub track_no: Option<u16>, pub year: Option<u16>,
    pub genres: Vec<String>, pub duration_ms: u32, pub cover: Option<CoverId>,
    pub versions: Vec<TrackVersion>,    // best first; versions[0] plays by default
    pub state: TrackState, pub gain: ReplayGain, pub trim: Trim,
    pub bpm: Option<f32>, pub key: Option<MusicalKey>,
}
pub struct ArtistRef { pub id: ArtistId, pub name: String }
pub struct AlbumRef { pub id: AlbumId, pub title: String }
pub struct TrackState { pub liked: bool, pub rating: Option<u8>, pub play_count: u32, pub skip_count: u32,
                        pub last_played_at: Option<UnixMs>, pub added_at: UnixMs }
pub struct TrackVersion { pub id: VersionId, pub source: SourceId, pub item: String, pub format: AudioFormat,
                          pub size_bytes: Option<u64>, pub availability: Availability }
pub enum Availability { Online, Local, Downloaded, Missing }
pub struct AudioFormat { pub codec: Codec, pub sample_rate_hz: Option<u32>, pub bit_depth: Option<u8>,
                         pub channels: Option<u8>, pub bitrate_kbps: Option<u32> }
pub enum Codec { Flac, Alac, Wav, Aiff, Mp3, Aac, HeAac, Opus, Vorbis, Other }
pub struct ReplayGain { pub track_db: Option<f32>, pub track_peak: Option<f32>, pub album_db: Option<f32>, pub album_peak: Option<f32> }
pub struct Trim { pub start_ms: u32, pub end_ms: Option<u32> }          // Default = no trim
pub struct MusicalKey { pub pitch_class: u8 /* 0 = C */, pub minor: bool }
pub struct Album { pub id: AlbumId, pub title: String, pub artist: Option<ArtistRef>, pub year: Option<u16>, pub cover: Option<CoverId>,
                   pub track_count: u32, pub duration_ms: u64, pub compilation: bool, pub added_at: UnixMs }
pub struct Artist { pub id: ArtistId, pub name: String, pub album_count: u32, pub track_count: u32, pub cover: Option<CoverId> }
pub struct Playlist { pub id: PlaylistId, pub name: String, pub kind: PlaylistKind, pub track_count: u32, pub duration_ms: u64,
                      pub cover: Option<CoverId>, pub source: Option<SourceId>, pub sync: SyncState, pub updated_at: UnixMs,
                      pub rules: Option<SmartRules> /* kind = Smart */ }
pub enum PlaylistKind { Manual, Smart, Mix }
pub enum SyncState { LocalOnly, Synced, Pending, Conflict }
pub struct MatchKey { pub mbid: Option<String>, pub artist: String, pub title: String, pub album: Option<String>, pub duration_s: u16 }
```

- `AudioFormat::is_lossless()`: Flac, Alac, Wav, Aiff.
- `AudioFormat::rank() -> u32`: lossless beats lossy; then `bit_depth × sample_rate`; then bitrate scaled by codec efficiency (Opus 1.6, Aac/HeAac 1.3, Vorbis 1.3, Mp3 1.0).
- `versions` order: enabled source → `Local`/`Downloaded` before `Online` → `rank()` → source priority. `Missing` is always last.
- `MusicalKey::camelot() -> String`: `C` major = `8B`, `A` minor = `8A`.

## Errors

```rust
pub struct CoreError { pub code: ErrorCode, pub message: String, pub retryable: bool, pub source: Option<SourceId> }
pub enum ErrorCode { Offline, Timeout, Unauthorized, PermissionDenied, NotFound, Unsupported, RateLimited { retry_after_ms: Option<u64> },
                     Conflict, InvalidInput, MediaUnplayable, DeviceUnavailable, StorageFull, Corrupt, Internal,
                     Certificate { sha256: String } /* unknown or self-signed */, BlockedByBrowser /* CORS or mixed content */ }
```

- `message` is for logs. The UI shows a translated string chosen by `code`.
- Never put a URL query, token, password or full path of a user's file in `message`.

## Runtime

The browser has no `Send` futures and no `tokio::time`, so engine code only uses this trait.

```rust
#[cfg(not(target_family = "wasm"))] pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
#[cfg(target_family = "wasm")]      pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;
pub trait MaybeSend {}  // blanket: Send on native, everything on wasm
pub trait MaybeSync {}  // blanket: Sync on native, everything on wasm

pub trait Runtime: MaybeSend + MaybeSync + 'static {
    fn spawn(&self, name: &'static str, fut: BoxFut<'static, ()>) -> TaskHandle;  // dropping the handle cancels
    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()>;
    fn unix_ms(&self) -> UnixMs;
    fn mono_ms(&self) -> u64;
}
```

- Allowed everywhere: `tokio::sync` (`watch`, `mpsc`, `broadcast`, `oneshot`). Not allowed outside adapters: `tokio::spawn`, `tokio::time`, `std::time::Instant`, `std::thread`.
- `au-testkit::FakeRuntime` has a virtual clock. Tests never sleep for real.

## Platform

What the core needs from the device. Desktop: PLT-02. Browser: PLT-06. Android: AND-01.

```rust
pub struct Secret(String);          // Debug prints ***; does not implement Serialize; read it only through expose()
pub trait SecretStore: MaybeSend + MaybeSync {
    fn get<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<Option<Secret>, CoreError>>;
    fn set<'a>(&'a self, key: &'a str, value: &'a Secret) -> BoxFut<'a, Result<(), CoreError>>;
    fn delete<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<(), CoreError>>;
}
pub trait Platform: MaybeSend + MaybeSync {
    fn dirs(&self) -> Dirs;                                          // folders on disk, or names in browser storage
    fn device_name(&self) -> String;
    fn secrets(&self) -> Arc<dyn SecretStore>;
    fn network(&self) -> watch::Receiver<Network>;
    fn battery(&self) -> watch::Receiver<Option<Battery>>;           // None = runs on mains only
    fn utc_offset_min(&self, at: UnixMs) -> i32;                     // for "today" and streaks
}
pub struct Dirs { pub data: String, pub cache: String, pub logs: String }
pub enum Network { Unmetered, Metered, Offline }                     // Offline = no route at all; providers report whether a server answers
pub struct Battery { pub percent: u8, pub charging: bool }
```

- Secret keys: `source:<id>`, `login:<service>`, `connect:<group>`.
- `pub enum Service { Source(SourceId), Lrclib, ListenBrainz, LastFm, Art, Translate, Relay, Widget(WidgetId) /* one with a `net:` permission */, Assets /* dictionary and font files of this project */ }`: every request names its service, and Settings lists them all. A new outside service means a new variant.
