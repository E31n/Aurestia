# 02 · Media providers

One trait for local folders, Subsonic, Jellyfin and external plugins.

```rust
pub enum SourceKind { Local, Subsonic, Jellyfin, HttpPlugin }
pub struct SourceConfig { pub id: SourceId, pub kind: SourceKind, pub name: String, pub enabled: bool, pub priority: i32,
                          pub base_url: Option<String>, pub username: Option<String>, pub options: serde_json::Value }
bitflags! { pub struct Capabilities: u32 {
    const INDEXABLE = 1; const LIVE_SEARCH = 2; const LIKES = 4; const RATINGS = 8; const PLAYLISTS_READ = 16; const PLAYLISTS_WRITE = 32;
    const LYRICS = 64; const WORD_LYRICS = 128; const SIMILAR = 256; const REPORT = 512; const TRANSCODE = 1024; const QUEUE_SYNC = 2048;
    const CHANGE_FEED = 4096; } }
pub struct Health { pub latency_ms: u32, pub server_name: String, pub server_version: Option<String>, pub capabilities: Capabilities, pub warning: Option<String> }

pub trait MediaProvider: MaybeSend + MaybeSync {
    fn source(&self) -> SourceId;
    fn kind(&self) -> SourceKind;
    fn capabilities(&self) -> Capabilities;
    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>>;
    fn scan<'a>(&'a self, since: Option<SyncCursor>, sink: &'a mut dyn ScanSink) -> BoxFut<'a, Result<SyncCursor, CoreError>>;
    fn resolve<'a>(&'a self, item: &'a str, req: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>>;
    // The rest default to Err(Unsupported).
    fn search<'a>(&'a self, query: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>>;
    fn cover<'a>(&'a self, key: &'a str, px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>>;
    fn lyrics<'a>(&'a self, item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>>;
    fn set_liked<'a>(&'a self, item: &'a str, liked: bool) -> BoxFut<'a, Result<(), CoreError>>;
    fn set_rating<'a>(&'a self, item: &'a str, rating: Option<u8>) -> BoxFut<'a, Result<(), CoreError>>;
    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>>;
    fn write_playlist<'a>(&'a self, op: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>>;
    fn report<'a>(&'a self, ev: &'a PlaybackReport) -> BoxFut<'a, Result<(), CoreError>>;
    fn similar<'a>(&'a self, item: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>>;
}

pub trait Providers: MaybeSend + MaybeSync {          // the engine implements it; sync, lyrics, covers and downloads ask it
    fn get(&self, id: SourceId) -> Option<Arc<dyn MediaProvider>>; fn enabled(&self) -> Vec<Arc<dyn MediaProvider>>; }

pub trait ScanSink: MaybeSend {
    fn batch(&mut self, batch: ScanBatch) -> BoxFut<'_, Result<(), CoreError>>;                 // ready once it is stored, so a fast source waits for the database
    fn known(&mut self) -> BoxFut<'_, Result<BTreeMap<String, Stamp>, CoreError>>;              // what the library already has of this source, by item
    fn unchanged(&mut self, items: Vec<String>) -> BoxFut<'_, Result<(), CoreError>>;           // seen again, nothing new: a missing one is back
    fn cancelled(&self) -> bool;
}
pub struct Stamp { pub size_bytes: Option<u64>, pub modified_at: Option<UnixMs> }
pub struct ScanBatch { pub upserts: Vec<RemoteTrack>, pub removed: Vec<String>, pub done: u32, pub total: Option<u32> }
pub struct SyncCursor(pub String);     // opaque to everyone except the provider that made it

pub struct RemoteTrack {
    pub item: String, pub title: String, pub artists: Vec<String>, pub album: Option<String>, pub album_artist: Option<String>,
    pub disc_no: Option<u16>, pub track_no: Option<u16>, pub year: Option<u16>, pub genres: Vec<String>, pub duration_ms: u32,
    pub format: AudioFormat, pub size_bytes: Option<u64>, pub path: Option<String>, pub cover_key: Option<String>,
    pub mbid_recording: Option<String>, pub mbid_album: Option<String>, pub gain: ReplayGain,
    pub liked: Option<bool>, pub rating: Option<u8> /* 0 = not rated, None = the server does not say */, pub play_count: Option<u32>, pub last_played_at: Option<UnixMs>,
    pub added_at: Option<UnixMs>, pub modified_at: Option<UnixMs>, pub compilation: Option<bool>,
}
pub struct StreamRequest { pub max_kbps: Option<u32>, pub accept: Vec<Codec>, pub start_ms: u32 }
pub enum StreamSource {
    File { path: String },
    Http { url: Private /* often with a token */, headers: Vec<Header>, supports_range: bool, content_length: Option<u64>, expires_at: Option<UnixMs>, format: AudioFormat },
    Blob { key: String },              // browser storage
}
pub struct Header { pub name: String, pub value: Private }
pub struct PlaybackReport { pub item: String, pub state: ReportState, pub position_ms: u32, pub started_at: UnixMs, pub rate: f32 }
pub enum ReportState { Started, Progress, Paused, Stopped, Scrobble }
pub struct RemotePlaylist { pub key: String, pub name: String, pub items: Vec<String>, pub revision: Option<String>, pub writable: bool }
pub enum PlaylistWrite { Create { name: String, items: Vec<String> }, Replace { key: String, items: Vec<String>, base: Option<String> },
                         Rename { key: String, name: String, base: Option<String> }, Delete { key: String, base: Option<String> } }     // base: the revision the user was looking at. None: this source has none
pub struct SimilarItem { pub item: String, pub score: f32 }
```

## Rules

- `scan` pushes batches of at most 500 and checks `cancelled()` between batches. Then it returns `Cancelled`: what is stored stays, no cursor is saved, nothing counts as removed. A failed scan never reports items as removed either.
- A local scan asks `known()` once. A folder in which nothing changed is reported with `unchanged` and no file in it is opened. A folder with any change is read again as a whole, because only all of its songs together tell whether it is a compilation. What is gone is reported as removed.
- A provider without `INDEXABLE` (a streaming plugin) is never scanned. It answers `search` live, and a track is stored only when the user plays, likes or adds it.
- `resolve` is called right before playback and again after `expires_at`. It never downloads the whole file.
- Secrets are not in `SourceConfig`. The engine reads them from `Platform::secrets` and hands them over when it builds the provider.
- An `item` names one file or song for good. For local files it is `<root id>/<path below the root>`, so two folders can both hold `Album/01.flac`.
- `SourceConfig.options` per kind: `Local` `{ "roots": [{ "id": "a1", "path": "D:/Music" }] }`, where the id is made once and stays when the user points it to another folder; `Jellyfin` adds `{ "userId": "…" }`; every server kind may have `{ "certificateSha256": "…" }` after the user trusted a certificate.

## Verified server facts (2026-12-24)

- Navidrome sends `Access-Control-Allow-Origin: *` and exposes `x-content-duration`, so the browser app can talk to it directly.
- Navidrome advertises `transcodeOffset`, `formPost`, `songLyrics` v1+v2, `indexBasedQueue`, `transcoding`, `playbackReport`, `topSongsByArtistId`, `apiKeyAuthentication`, and `sonicSimilarity` when a provider is configured. Always read `getOpenSubsonicExtensions`; never assume from the server name.
- `songLyrics` v2 (`enhanced=true`) returns word timing (`cueLine`/`cue` with UTF-8 byte offsets) and translation/pronunciation layers.
- Jellyfin's `CorsHosts` defaults to `*`.
