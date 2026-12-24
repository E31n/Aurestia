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
    pub album: Option<AlbumRef>,        // of the best version. Other versions can be on other albums
    pub disc_no: Option<u16>, pub track_no: Option<u16>, pub year: Option<u16>,
    pub genres: Vec<String>, pub duration_ms: u32, pub cover: Option<CoverId>,
    pub versions: Vec<TrackVersion>,    // best first, the first one plays by default. Empty: no source has this song any more
    pub state: TrackState, pub trim: Trim,
    pub bpm: Option<f32>, pub key: Option<MusicalKey>,
}
pub struct ArtistRef { pub id: ArtistId, pub name: String }
pub struct AlbumRef { pub id: AlbumId, pub title: String }
pub struct TrackState { pub liked: bool, pub rating: Option<u8>, pub play_count: u32, pub skip_count: u32,
                        pub last_played_at: Option<UnixMs>, pub added_at: UnixMs }
pub struct TrackVersion { pub id: VersionId, pub source: SourceId, pub item: String, pub title: String, pub album: Option<AlbumRef>, pub format: AudioFormat,
                          pub size_bytes: Option<u64>, pub availability: Availability, pub gain: ReplayGain }     // masters differ in loudness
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
- `versions` order: `Local`/`Downloaded` before `Online` → `rank()` → source priority. `Missing` is always last. Versions of a source that is switched off are not in the list, not even downloaded ones.
- `disc_no` and `track_no` are those of the best version. In an [`AlbumDetail`](04-engine.md#supporting-types), and when an album is played, they are those of that album.
- A track without versions, or with only `Missing` ones, stays in lists and playlists, is drawn faint and cannot be played. Never index `versions[0]`; use `first()`.
- `MusicalKey::camelot() -> String`: `C` major = `8B`, `A` minor = `8A`.

## Errors

```rust
pub struct CoreError { pub code: ErrorCode, pub message: String, pub retryable: bool, pub source: Option<SourceId> }
pub enum ErrorCode { Offline, Timeout, Unauthorized, PermissionDenied, NotFound, Unsupported, RateLimited { retry_after_ms: Option<u64> },
                     Conflict, InvalidInput, MediaUnplayable, DeviceUnavailable, StorageFull, Corrupt, Internal, Cancelled /* on purpose: never shown */,
                     Certificate { sha256: String } /* unknown or self-signed */, BlockedByBrowser /* CORS or mixed content */ }
```

- `message` is for logs. The UI shows a translated string chosen by `code`.
- Never put a URL query, token, password or full path of a user's file in `message`.

## Reading documents

```rust
pub fn read_tolerant<T: DeserializeOwned>(value: serde_json::Value) -> (Option<T>, Vec<Problem>);
pub struct Problem { pub path: String /* layouts.landscape.tiles[3].style.variant */, pub message: String }
```

- For lobbies, skins, widget manifests and packs. When a part cannot be read, that part is taken out, named, and reading starts again. A field with a default falls back to it (`fit`, `corner`). A required one takes along the smallest thing that needs it: an effect without a readable `effect` leaves its list, a tile without `rect` leaves the lobby. The rest of the list and everything else stays. `None` only when nothing usable is left, or after 100 problems: such a document is not one of ours, and every problem means reading again.
- A field nobody knows is a mistake like any other: it is named and taken out, so a newer document is noticed. The `config` of a tile and the `args` of an action belong to their widget or action and are kept as they are.
- Paths count as the author wrote the lists, also after something was taken out. Numbers that do not fit (`1e100`) are mistakes too.
- One mistake counts as one problem, also when it takes something along.
- **Nothing gets lost by saving.** A document with parts left out is never written over: the first change makes a copy, and the original waits for an app that understands it.
- Built with `serde_path_to_error`; tried on 2026-12-24 with 60 tiles of two mistakes each: 19 ms in a debug build.

## Runtime

The browser has no `Send` futures and no `tokio::time`, so engine code only uses this trait.

```rust
#[cfg(not(target_family = "wasm"))] pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
#[cfg(target_family = "wasm")]      pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;
// Native: a real bound, so `Arc<dyn Trait>` may move between threads. An empty marker would not allow that.
#[cfg(not(target_family = "wasm"))] pub trait MaybeSend: Send {}  #[cfg(not(target_family = "wasm"))] impl<T: Send + ?Sized> MaybeSend for T {}
#[cfg(target_family = "wasm")]      pub trait MaybeSend {}        #[cfg(target_family = "wasm")]      impl<T: ?Sized> MaybeSend for T {}
// MaybeSync: the same with Sync

pub trait Runtime: MaybeSend + MaybeSync + 'static {
    fn spawn(&self, name: &'static str, fut: BoxFut<'static, ()>) -> TaskHandle;  // dropping the handle cancels
    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()>;
    fn unix_ms(&self) -> UnixMs;
    fn mono_ms(&self) -> u64;                                                     // the one clock behind every `…_mono_ms` field
}
```

- Allowed everywhere: `tokio::sync` (`watch`, `mpsc`, `broadcast`, `oneshot`). Not allowed outside adapters: `tokio::spawn`, `tokio::time`, `std::time::Instant`, `std::thread`.
- `mono_ms` never jumps and is the same everywhere in the app. In the browser that is `performance.timeOrigin + performance.now()`, because page and worker start counting at different moments. Screens read it through [`EngineApi::mono_ms`](04-engine.md).
- `au-testkit::FakeRuntime` has a virtual clock. Tests never sleep for real.

## Platform

What the core needs from the device. Desktop: PLT-02. Browser: PLT-06. Android: AND-01.

```rust
pub struct Secret(String);          // Debug prints ***. Read it only through expose(). Serialising it is an error, except inside `crossing`
pub struct Private(String);         // text that is kept and sent like any other, but does not show up in logs: Debug prints ***. Read it through expose()
pub fn crossing<R>(f: impl FnOnce() -> R) -> R;     // used by the two bridges only (browser worker, Android), never for a file, a log or the network. Counts for this thread alone, also after a panic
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
    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>>;       // what only the platform knows: no keychain, storage that may be cleared
    fn read_chosen<'a>(&'a self, path: &'a str, max_bytes: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>>;     // a file the user just picked, anywhere. The browser has bytes instead: Unsupported
}
pub struct Dirs { pub data: String, pub cache: String, pub logs: String }
pub enum Network { Unmetered, Metered, Offline }                     // Offline = no route at all; providers report whether a server answers
pub struct Battery { pub percent: u8, pub charging: bool }

pub trait Files: MaybeSend + MaybeSync {      // covers, art, downloads, widgets, packs. On disk, or the browser's private storage. Paths lie inside `Dirs`
    fn read<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<Vec<u8>, CoreError>>;
    fn read_at<'a>(&'a self, path: &'a str, start: u64, len: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>>;     // a part, for playing saved songs
    fn write<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<(), CoreError>>;       // whole or not at all; makes missing folders
    fn append<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<u64, CoreError>>;     // the new length
    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> BoxFut<'a, Result<(), CoreError>>;
    fn remove<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<(), CoreError>>;                      // a file, or a folder with all it holds
    fn list<'a>(&'a self, folder: &'a str) -> BoxFut<'a, Result<Vec<FileInfo>, CoreError>>;
}
pub struct FileInfo { pub name: String, pub folder: bool, pub bytes: u64, pub modified_at: UnixMs }
```

- `Files` for a disk is `DiskFiles` (PLT-02, also used on Android), for the browser `WebFiles` (PLT-06). The user's own music folders do not go through it, and neither does `FileInput::Path`: that is `Platform::read_chosen`.
- Some things only the page can do in a browser: `storage.persist()`, battery, sound output, file pickers. The page part of PLT-06 does them and reports to the worker.
- Secret keys: `source:<id>`, `login:<service>`, `connect:<group>`.
- `pub enum Service { Source(SourceId), Lrclib, ListenBrainz, LastFm, Art, Translate, Relay, Widget(WidgetId) /* one with a `net:` permission */, Assets /* dictionary and font files of this project */ }`: every request names its service, and Settings lists them all. A new outside service means a new variant.
