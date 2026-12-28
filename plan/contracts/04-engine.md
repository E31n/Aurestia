# 04 · Engine: intents, slices, queries

UIs render slices and dispatch intents. They hold no business logic.

```rust
pub trait EngineApi: MaybeSend + MaybeSync {
    fn dispatch(&self, intent: Intent);                                   // never blocks, never fails
    fn slices(&self) -> &Slices;
    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>>;  // one widget, so only its tile is drawn again. Never mounts: 07-widgets, "Frame"
    fn query(&self, q: Query) -> BoxFut<'static, Result<QueryResult, CoreError>>;   // paged reads. Dropping the future cancels
    fn next_notice(&self) -> BoxFut<'static, Notice>;                     // toasts, each one handed out once
    fn next_request(&self) -> BoxFut<'static, UiRequest>;                 // things only a screen can do, each one handed out once
    fn tap(&self) -> Option<Arc<dyn PcmTap>>;                             // visualisers read this, not a slice
    fn mono_ms(&self) -> u64;                                             // the clock of every `…_mono_ms` field
    fn next_seek_sequence(&self) -> u64;                                  // from 1, always higher, one count for all windows of this engine
}
pub struct Slices {                                                       // latest value wins; cheap to clone
    pub playback: watch::Receiver<Arc<PlaybackSlice>>, pub queue: watch::Receiver<Arc<QueueSlice>>,
    pub library: watch::Receiver<Arc<LibrarySlice>>,   pub sources: watch::Receiver<Arc<SourcesSlice>>,
    pub lyrics: watch::Receiver<Arc<LyricsSlice>>,     pub theme: watch::Receiver<Arc<ThemeSlice>>,
    pub home: watch::Receiver<Arc<HomeSlice>>,         pub widgets: watch::Receiver<Arc<WidgetsSlice>>,
    pub downloads: watch::Receiver<Arc<DownloadsSlice>>, pub settings: watch::Receiver<Arc<SettingsSlice>>,
    pub connect: watch::Receiver<Arc<ConnectSlice>>,   pub sound: watch::Receiver<Arc<SoundSlice>>,
    pub system: watch::Receiver<Arc<SystemSlice>>,
}
pub struct Notice { pub level: NoticeLevel, pub key: String, pub args: BTreeMap<String, String>, pub action: Option<Intent> }
pub enum NoticeLevel { Info, Success, Warning, Error }
pub enum UiRequest { Open { route: Route }, Command { id: String, grants: Option<Vec<Permission>> /* None: the user of this device chose it. Some: a widget or an imported lobby asks, and this is all it may do */ }, Browse { url: Private, ask: bool }, Raise }     // from tiles, tray, command line, browser logins. The shell carries them out
```

- In the browser and on Android a stand-in implements `EngineApi` and exchanges messages with the real engine. Everything here except `tap` therefore crosses as data: MessagePack in the browser (ADR-27), JSON text on Android (ADR-31).
- Notices and requests wait in line until a screen asks for the next one (16 of each, then the oldest goes). So nothing is lost before the first screen is there or while a phone is being turned, and nothing is done twice, as long as the engine lives. Dropping the future loses nothing either: a stand-in keeps what arrives for a future that is gone, for the next one.
- Something that lasts, like a missing keychain, is no notice: it is in `SystemSlice.warnings`.
- A new value for something continuous (volume, seek, speed, pitch, balance, EQ, crossfade, ambient) replaces a waiting one. All other intents are carried out one by one, in order.

## Intents

```rust
pub enum Intent { Playback(PlaybackIntent), Queue(QueueIntent), Library(LibraryIntent), Playlist(PlaylistIntent), Source(SourceIntent),
                  Lyrics(LyricsIntent), Theme(ThemeIntent), Home(HomeIntent), Widget(WidgetIntent), Download(DownloadIntent),
                  Settings(SettingsIntent), Sound(SoundIntent), Connect(ConnectIntent) }

pub enum PlaybackIntent { Toggle, Play, Pause, Stop, Next, Previous, SeekTo { ms: u32, play: u64 /* the play the user saw; another one ignores it */, sequence: u64 /* from `next_seek_sequence` when the user lets go. 0: no seek bar waits for it (media keys, actions) */ }, SeekBy { delta_ms: i32 }, SetVolume { value: f32 }, SetMuted { on: bool },
    SetSpeed { value: f32 }, SetPitch { semitones: f32 }, SetLoop { range: Option<Span> }, SetEq { curve: Option<EqCurve> }, SetGainMode { mode: GainMode },
    SetCrossfade { ms: u32 }, SetBalance { value: f32 }, SetMono { on: bool }, SetSkipSilence { on: bool }, SetAmbient { layers: Vec<AmbientLayer> },
    Sleep { mode: SleepMode }, StopAfterCurrent { on: bool }, SelectVersion { track: TrackId, version: VersionId }, SelectOutput { device: Option<String> } }
pub enum SleepMode { Off, After { minutes: u32 }, EndOfTrack, EndOfQueue }

pub enum QueueIntent { Play { what: PlayTarget, start: Start, shuffle: Option<ShuffleMode> }, PlayNext { what: PlayTarget }, Append { what: PlayTarget }, Remove { queue: QueueId, ordinals: Vec<u32> },
    Move { queue: QueueId, ordinal: u32, before: Option<u32> /* None: to the end */ }, JumpTo { queue: QueueId, ordinal: u32 }, Clear { queue: QueueId }, SetShuffle { mode: ShuffleMode }, SetRepeat { mode: RepeatMode },
    Switch { queue: QueueId }, Create { name: String, icon: String }, Rename { queue: QueueId, name: String }, Delete { queue: QueueId } }
pub enum PlayTarget { Tracks(Vec<TrackId>), Album(AlbumId), Artist(ArtistId), Playlist(PlaylistId), Folder { source: SourceId, path: String }, Liked, Mix(MixKind),
    List { filter: TrackFilter, sort: TrackSort } /* a whole sorted list, without sending its ids */, Remote { source: SourceId, items: Vec<RemoteTrack> } }
pub enum Start { First, Place { index: u32 }, Song { id: TrackId }, Bookmark { ms: u32 } /* one track, seek in place if current */ }
pub enum ShuffleMode { Off, Tracks, Albums, Smart }
pub enum RepeatMode { Off, All, One }
pub enum MixKind { SongRadio { seed: TrackId }, VibeRadio { seed: TrackId }, ForgottenFavorites, RecentlyAdded, OnThisDay, MostPlayed }

pub enum LibraryIntent { SetLiked { what: PlayTarget, on: bool }, SetRating { what: PlayTarget, rating: Option<u8> }, SetTrim { track: TrackId, trim: Trim },
    AddBookmark { track: TrackId, start_ms: u32, end_ms: Option<u32>, label: String, note: String }, EditBookmark { id: BookmarkId, label: String, note: String },
    RemoveBookmark { id: BookmarkId }, SplitVersion { version: VersionId }, MergeTracks { keep: TrackId, merge: TrackId } }
pub enum PlaylistIntent { Create { name: String, what: Option<PlayTarget>, source: Option<SourceId> }, Rename { id: PlaylistId, name: String }, Delete { id: PlaylistId },
    Add { id: PlaylistId, what: PlayTarget }, Remove { id: PlaylistId, spots: Vec<Spot> }, Move { id: PlaylistId, from: Spot, to: u32 },
    SaveSmart { id: Option<PlaylistId>, name: String, rules: SmartRules }, KeepMine { id: PlaylistId }, TakeTheirs { id: PlaylistId } }
pub struct Spot { pub index: u32, pub track: TrackId }      // a sync may have moved things: when the song is no longer at this place, the nearest same song is meant
pub enum SourceIntent { Add { config: SourceConfig, secret: Option<Secret> }, Update { config: SourceConfig, secret: Option<Secret> },
    Remove { id: SourceId }, SetEnabled { id: SourceId, on: bool }, SetPriority { id: SourceId, priority: i32 }, Rescan { id: SourceId, full: bool }, CancelScan { id: SourceId },
    Plugin { change: PluginChange } }   // PluginChange { Toggle { id, on }, Set { id, key, value: Option<Secret> }, Reload }
pub enum LyricsIntent { Refetch, Search { artist: String, title: String }, Select { key: String }, SetText { body: String /* the user's own, empty removes it */ }, SetOffset { ms: i32 }, SetLayers { layers: LyricLayers }, Translate }
pub enum ThemeIntent { SetMode { mode: ThemeMode }, SetAccent { accent: Accent }, SetContrast { percent: u8 }, SetReduceMotion { on: Option<bool> }, SystemLooks { dark: bool } }
pub enum HomeIntent { Apply { preset: PresetId }, SaveAs { name: String }, Rename { preset: PresetId, name: String }, Delete { preset: PresetId }, Edit { op: EditOp }, Undo, Redo,
    Act { action: Action } /* somebody touched a tile or a picture */, Sound { sound: SoundRef } /* a short one, of the skin or of a reaction */, SaveSkin { skin: Skin }, DeleteSkin { id: String }, ImportPack { file: FileInput }, ConfirmImport { review: String /* PackReview.id */, grants: Vec<Permission>, allow_hosts: Vec<String> }, RetryArt }
pub enum WidgetIntent { Inspect { source: WidgetSource }, Install { review: String /* WidgetReview.id */, grants: Vec<Permission> }, Remove { id: WidgetId }, SetGrants { id: WidgetId, grants: Vec<Permission> },
    Mount { instance: String, id: WidgetId, width: f32, height: f32, config: serde_json::Value }, Unmount { instance: String }, Press { instance: String, node: String },
    SaveOwn { id: Option<WidgetId>, manifest: serde_json::Value }, Preview { instance: String, manifest: serde_json::Value, width: f32, height: f32, config: serde_json::Value } }     // both for the builder
pub enum DownloadIntent { Add { what: PlayTarget, quality: Quality }, Cancel { version: VersionId } /* also deletes a finished one */, Remove { what: PlayTarget }, SetCacheLimit { bytes: u64 }, PauseAll, ResumeAll }
pub enum SettingsIntent { Set { key: SettingKey, value: serde_json::Value }, Reset { key: SettingKey }, Login { service: LoginService, secret: Option<Secret> }, Logout { service: LoginService } }
pub enum LoginService { ListenBrainz, LastFm, Translate }      // Last.fm: Login without a secret starts its browser login
pub enum SoundIntent { SaveEq { id: Option<EqProfileId>, name: String, curve: EqCurve }, DeleteEq { id: EqProfileId }, ImportEq { name: String, text: String /* AutoEq or Equalizer APO */ }, UseHeadphones { key: String },
    SaveDevice { device: String }, ForgetDevice { device: String } }      // SaveDevice stores the current sound for that output
pub enum ConnectIntent { MakePairLink, Pair { link: Private }, Unpair { device: String }, Control { device: Option<String> }, MoveTo { device: String }, MoveHere { device: String },
    CreateRoom { name: String }, JoinRoom { link: Private }, LeaveRoom, SetRoom { guests_can_add: bool, share_audio: bool } }
pub enum FileInput { Path(String), Bytes(Vec<u8>) /* the browser has no paths */ }
```

- An `ordinal` names one entry of a queue: given when it is added, never changed, never used twice in that queue. Where it stands is another matter: that is its place in play order. `before` in `Move` is an ordinal too. An intent with an ordinal that has left the queue changes nothing and says "The queue has changed".
- **`PlayTarget` names songs everywhere**, not only for playing. `Remote` songs, which the library does not have yet, are stored first. So a result of a live search can be liked, rated, downloaded or put in a playlist like any other song.
- **What is confirmed is what was reviewed.** A pack or widget is read once, kept as it is, and named by its SHA-256 (`id` of the review). `ConfirmImport` and `Install` carry that name. When it is not the review on the screen any more, nothing happens and a notice says so.
- Some intents hold a [`Secret`](01-core.md#platform). Only the bridges write an intent as bytes, and only its variant names are logged.

## Slices

```rust
pub struct PlaybackSlice { pub status: PlayStatus, pub play: u64 /* new for every start of a song, also when it repeats */, pub track: Option<Track>, pub version: Option<VersionId>, pub format: Option<AudioFormat>, pub position_ms: u32, pub at_mono_ms: u64, pub seek_sequence: u64 /* the highest one of a SeekTo that this already contains, 0 = none */,
    pub duration_ms: u32, pub buffered: Vec<Span>, pub dsp: DspSettings, pub loop_range: Option<Span>, pub sleep: Option<SleepState>, pub output: Option<OutputDevice>,
    pub outputs: Vec<OutputDevice>, pub ambient: Vec<AmbientLayer>, pub stop_after_current: bool, pub transcoded: bool, pub error: Option<CoreError> }
pub enum PlayStatus { Idle, Loading, Playing, Paused, Buffering, Failed }
pub struct SleepState { pub mode: SleepMode, pub ends_at_mono_ms: Option<u64> }
pub struct QueueSlice { pub active: QueueId, pub queues: Vec<QueueSummary>, pub count: u32, pub current: Option<QueueItem>, pub place: Option<u32> /* of `current`, from 0 */, pub next: Vec<QueueItem> /* up to 50 */, pub after_current_ms: u64 /* all entries after `current`, also beyond `next`: each once, trimmed, at normal speed */,
    pub shuffle: ShuffleMode, pub repeat: RepeatMode, pub revision: u64 /* bumps when entries come, go or move, not when the next song starts */ }
pub struct QueueItem { pub ordinal: u32, pub track: TrackId, pub title: String, pub artist: String, pub cover: Option<CoverId>, pub duration_ms: u32, pub origin: ItemOrigin }
pub enum ItemOrigin { Context, UserNext, Autoplay }
pub struct QueueSummary { pub id: QueueId, pub name: String, pub icon: String, pub count: u32, pub current_title: Option<String>, pub position_ms: u32, pub speed: f32 }
pub struct LibrarySlice { pub tracks: u32, pub albums: u32, pub artists: u32, pub total_ms: u64, pub analysed: u32, pub revision: u64 }      // revision bumps when lists must refetch
pub struct SourcesSlice { pub sources: Vec<SourceStatus>, pub plugins: Vec<PluginStatus>, pub plugin_folder: Option<String> }   // folder: None where the app cannot start any
pub struct PluginStatus { pub id: String, pub name: String, pub description: String, pub version: String, pub author: String, pub icon: String,
    pub on: bool, pub state: PluginState, pub page: Option<String>, pub options: Vec<PluginOption> }
pub enum PluginState { Off, Starting, Running, Failed { message: String } }
pub struct SourceStatus { pub config: SourceConfig, pub state: SourceState, pub tracks: u32, pub last_sync_at: Option<UnixMs>, pub capabilities: Capabilities }
pub enum SourceState { Idle, Syncing { done: u32, total: Option<u32> }, Offline, NeedsLogin, Failed { error: CoreError } }
pub struct LyricsSlice { pub track: Option<TrackId>, pub state: LyricsState, pub doc: Option<Arc<LyricsDoc>>, pub choices: Vec<LyricsChoice>, pub offset_ms: i32, pub layers: LyricLayers, pub translating: bool }
pub struct ThemeSlice { pub mode: ThemeMode, pub accent: Accent, pub tokens: Arc<ThemeTokens>, pub contrast: u8, pub reduce_motion: bool, pub backdrop: Option<CoverId> }
pub struct HomeSlice { pub doc: Arc<HomeDoc>, pub problems: Vec<Problem> /* what this app could not read in it */, pub copy_on_edit: bool /* built in, newer, or with such parts: the first change makes a copy */, pub skin: Arc<Skin>, pub skins: Arc<Vec<Skin>> /* all to choose from */, pub scene: ArtState, pub hero: ArtState, pub pictures: BTreeMap<String, ArtState> /* tile backgrounds by tile id, clips of reactions as `hero/<index>` and `scene/<index>` */, pub presets: Vec<PresetSummary>, pub can_undo: bool, pub can_redo: bool, pub pending_import: Option<PackReview> }
pub struct WidgetsSlice { pub installed: Vec<WidgetInfo> /* built-in, installed, own */, pub problems: BTreeMap<String, Vec<Problem>> /* by instance */, pub review: Option<WidgetReview> }
pub struct DownloadsSlice { pub items: Vec<DownloadItem>, pub used_bytes: u64, pub cache_bytes: u64, pub cache_limit: u64, pub free_bytes: Option<u64>, pub paused: bool }
pub struct SettingsSlice { pub values: Arc<BTreeMap<SettingKey, serde_json::Value>>, pub logins: Vec<LoginStatus> }
pub struct LoginStatus { pub service: LoginService, pub state: LoginState }     pub enum LoginState { Off, Waiting { url: Private }, On { name: String }, Failed { error: CoreError } }
pub struct SoundSlice { pub eq_profiles: Vec<EqProfile>, pub devices: Vec<DeviceProfile>, pub active_eq: Option<EqProfileId> }
pub struct EqProfile { pub id: EqProfileId, pub name: String, pub origin: EqOrigin, pub curve: EqCurve }     pub enum EqOrigin { Builtin, Headphones, Imported, User }
pub struct DeviceProfile { pub device: String, pub name: String, pub eq: Option<EqProfileId>, pub gain_mode: Option<GainMode>, pub quality: Option<Quality>, pub volume: Option<f32> }
pub struct SystemSlice { pub network: Network, pub battery: Option<Battery>, pub version: String, pub warnings: Vec<SystemWarning> }
pub enum SystemWarning { SecretsInFile /* no keychain */, StorageMayBeCleared /* the browser gave no lasting storage */, PartFailed { name: String } /* a module broke; restarting the app helps */, DatabaseRestored { from: UnixMs }, DatabaseRebuilt }
pub struct ConnectSlice { pub relay: LinkState, pub devices: Vec<PeerDevice>, pub controlling: Option<String>, pub pair_link: Option<Private>, pub room: Option<RoomState> }     pub enum LinkState { Off, Connecting, Online, Failed { error: CoreError } }
pub struct PeerDevice { pub id: String, pub name: String, pub kind: DeviceKind, pub online: bool, pub playing: Option<String> }     pub enum DeviceKind { Desktop, Phone, Tablet, Browser }
pub struct RoomState { pub name: String, pub link: Private, pub people: Vec<Person>, pub guests_can_add: bool, pub share_audio: bool }     pub struct Person { pub id: String, pub name: String, pub host: bool, pub me: bool }
```

- Position: `PlaybackSlice::position_at(mono_now)`, that is `position_ms + (mono_now - at_mono_ms) × speed` while `Playing`, and never past the end. The slice changes 4 times a second at most. A new speed comes with a new `position_ms` and `at_mono_ms`, so the shown time never jumps.
- After letting go of the seek bar, a screen keeps showing the chosen time until `seek_sequence` has reached its own number, or `play` changes. A slice that was still on its way cannot pull the bar back. Everybody's numbers come from the same count, so this also holds for two windows and for two seeks in one tick of the clock. Seeks are carried out in the order in which they arrive.
- With an A-B loop, `position_at` goes back to the start of the loop at its end.
- `Remove`, `Move`, `JumpTo` and `Clear` name the queue the user was looking at when the drag or the press began. When another queue is playing by then, nothing happens: an ordinal means something only within its own queue, and is never used again there.
- A slice is published only when its value changed (`PartialEq`).

## Queries

```rust
pub enum Query { TestSource { config: SourceConfig, secret: Option<Secret> } /* changes nothing. Dropping the future stops it, so an old address cannot answer for a new one */,
    Tracks { filter: TrackFilter, sort: TrackSort, offset: u32, limit: u32 }, Albums { filter: AlbumFilter, sort: AlbumSort, offset: u32, limit: u32 }, Artists { offset: u32, limit: u32 },
    Album { id: AlbumId }, Artist { id: ArtistId }, Playlists, PlaylistItems { id: PlaylistId, offset: u32, limit: u32 }, Folder { source: SourceId, path: String, offset: u32, limit: u32 },
    Search { text: String, limit: u32 }, SearchSource { source: SourceId, text: String, limit: u32 }, Queue { queue: Option<QueueId> /* None: the active one */, offset: u32, limit: u32 }, Recent { what: RecentKind, limit: u32 }, Bookmarks { track: Option<TrackId> }, Stats { range: StatsRange }, Cover { id: CoverId, px: u32 }, RemoteCover { source: SourceId, key: String, px: u32 }, TracksByIds { ids: Vec<TrackId> },
    Mixes, Headphones { text: String, limit: u32 }, ArtPreview { link: String }, Lobby { preset: PresetId }, ExportPack { preset: PresetId }, WidgetCatalog, WidgetManifest { id: WidgetId }, Waveform { track: TrackId }, Canvas { track: TrackId }, Blob { path: String } }
```

- `Waveform` gives 400 values from 0 to 255 for equal parts of the song, or an empty list when unavailable. It can measure a local copy even when background analysis is off.
- `limit` is capped at 500. `Cover` returns a cached file path on native and bytes on web. `Blob` reads a `path` from any slice in the browser, where paths are only keys.
- `Search` asks the library and answers at once. For sources that are not indexed (`LIVE_SEARCH` without `INDEXABLE`) the screen sends one `SearchSource` each and shows every answer, or its error, when it comes. What the library already has of it comes as `known`, with likes and everything.
- `RemoteCover` answers `Cover`, kept in the cover cache like all others.

## Settings keys

`SettingKey` is an enum with a default and a validator per key. Handlers read typed values only. `Ui(name)` is the one open key: the screens keep their own memory there.

| Key | Type | Default |
|---|---|---|
| `playback.quality.wifi` / `.metered` | `Quality` | `Original` / `Kbps192` |
| `playback.dsp` | `DspSettings`, saved as a whole | its own defaults |
| `playback.autoplay` / `playback.automix` | bool | false |
| `shuffle.rules` | `ShuffleRules` | 3, 1, 0.5, 0, 0 |
| `cache.limit_bytes` | u64 | 2 GiB desktop, 1 GiB Android, 500 MiB web |
| `downloads.quality` / `downloads.folder` / `downloads.metered` | `Quality` / string, empty = app folder / bool | `Original` / empty / false |
| `library.analysis` | bool | true on desktop, false elsewhere |
| `library.keep_when_off` | bool | true. Favourites and songs in own playlists stay visible while their source is off; false hides everything of it |
| `lyrics.online` / `lyrics.translate_always` | bool | true / false |
| `covers.online` | bool | true (missing covers are looked up online) |
| `lyrics.layers` | `LyricLayers` | readings on, the others off |
| `lyrics.translate_to` | language tag | `en` |
| `lyrics.translate_service` | `MyMemory` or `LibreTranslate { url }` | `MyMemory` |
| `theme.mode` / `.accent` / `.contrast` / `.reduce_motion` | as in `ThemeIntent` | `System` / `Auto` / 0 / follow the system |
| `scrobble.listenbrainz` / `scrobble.lastfm` | bool | false |
| `art.zerochan_user` | string | empty |
| `home.show_on_start` | bool | true |
| `connect.relay` / `connect.device_name` | string | empty: no relay / empty: the name the system has |
| `discord.presence` | bool | false |
| `desktop.close_action` | `Ask`, `Tray`, `Quit` | `Ask` |
| `app.language` | language tag, empty = system | empty |
| `privacy.offline_only` | bool | false (true blocks every host except the user's own sources) |
| `ui.<name>` | any JSON up to 16 KiB | none. Column widths, window place, chosen layouts, shortcuts |

`Quality`: `Original`, `Kbps320`, `Kbps256`, `Kbps192`, `Kbps128`, `Kbps96`. Lossy targets request Opus, or MP3 when the server cannot make Opus.

## Supporting types

```rust
pub enum TrackFilter { All, Liked, Album(AlbumId), Artist(ArtistId), Genre(String), Source(SourceId), Rules(SmartRules) }
pub enum AlbumFilter { All, Artist(ArtistId), Genre(String), Compilations, Source(SourceId) }
pub struct TrackSort { pub by: TrackSortKey, pub descending: bool }     pub enum TrackSortKey { Title, Artist, Album, Added, LastPlayed, PlayCount, Duration, Rating, Random /* daily, per playlist */ }
pub struct AlbumSort { pub by: AlbumSortKey, pub descending: bool }     pub enum AlbumSortKey { Title, Artist, Year, Added }
pub enum RecentKind { Added, Played, OnThisDay }                        pub enum StatsRange { Week, Month, Year, All }

pub struct SmartRules { pub match_all: bool, pub rules: Vec<Rule>, pub sort: TrackSort, pub limit: Option<u32> }     // at most 32 rules
pub struct Rule { pub field: RuleField, pub op: RuleOp, pub value: RuleValue, pub negate: bool }
pub enum RuleField { Title, Artist, Album, AlbumArtist, Genre, Year, DurationMs, Rating, Liked, PlayCount, SkipCount, LastPlayed, Added, Bpm, Key, Codec, Lossless, Source, InPlaylist }
pub enum RuleOp { Is, Contains, StartsWith, GreaterThan, LessThan, Between, WithinDays }
pub enum RuleValue { Text(String), Number(f64), Range { from: f64, to: f64 }, Flag(bool), Days(u32), Id(i64) }

pub struct QueueEntry { pub track: TrackId, pub album: Option<AlbumId>, pub artist: Option<ArtistId>, pub duration_ms: u32, pub origin: ItemOrigin, pub rating: Option<u8>, pub last_played_at: Option<UnixMs> }
pub struct ShuffleRules { pub artist_gap: u8, pub album_gap: u8, pub recency_weight: f32 /* 0 to 1 */, pub skip_under_s: u16, pub skip_rating_at_most: u8 }

pub enum QueryResult { SourceHealth(Health), Tracks(TrackPage), Albums(AlbumPage), Artists(ArtistPage), Album(AlbumDetail), Artist(ArtistDetail), Playlists(Vec<Playlist>), Folder(FolderPage), Search(SearchHits), Live(Vec<LiveHit>), Queue(QueuePage),
    Recent(Vec<RecentItem>), Bookmarks(Vec<Bookmark>), Stats(StatsReport), Cover(CoverData), Mixes(Vec<MixCard>), Headphones(Vec<HeadphoneHit>), ArtPreview(Result<ArtPreview, ArtProblem>), Lobby(Box<LobbyPreview>), WidgetCatalog(WidgetCatalog), WidgetManifest(serde_json::Value), Waveform(Vec<u8>), Canvas(Option<String>), Bytes(Vec<u8>) /* ExportPack, Blob */ }
pub struct MixCard { pub kind: MixKind, pub because: Option<String> /* a song or artist name */, pub covers: Vec<CoverId>, pub count: u32 }     pub struct HeadphoneHit { pub key: String, pub name: String, pub measured_by: String }
pub struct TrackPage { pub items: Vec<Track>, pub total: u32, pub offset: u32 }       // AlbumPage, ArtistPage alike
pub struct QueuePage { pub items: Vec<QueueItem> /* in play order */, pub total: u32, pub offset: u32, pub revision: u64 }
pub struct AlbumDetail { pub album: Album, pub discs: Vec<Vec<Track>> /* numbers and `album` are those of this album */ }     pub struct ArtistDetail { pub artist: Artist, pub albums: Vec<Album>, pub appears_on: Vec<Album>, pub top: Vec<Track> }
pub struct FolderPage { pub path: String, pub parent: Option<String>, pub folders: Vec<FolderEntry>, pub tracks: TrackPage }      pub struct FolderEntry { pub name: String, pub path: String, pub tracks: u32 }
pub struct SearchHits { pub tracks: Vec<Track>, pub albums: Vec<Album>, pub artists: Vec<Artist>, pub playlists: Vec<Playlist>, pub lyrics: Vec<LyricHit> }
pub struct LyricHit { pub track: Track, pub line: String, pub start_ms: Option<u32> }          pub struct LiveHit { pub track: RemoteTrack, pub known: Option<Track> }
pub struct RecentItem { pub at: UnixMs, pub album: Option<Album>, pub track: Option<Track> }
pub struct Bookmark { pub id: BookmarkId, pub track: TrackId, pub start_ms: u32, pub end_ms: Option<u32>, pub label: String, pub note: String, pub created_at: UnixMs }
pub struct StatsReport { pub plays: u32, pub listened_ms: u64, pub streak_days: u32, pub discovered: u32 /* songs first heard in this range */, pub top_tracks: Vec<Ranked>, pub top_artists: Vec<Ranked>, pub top_albums: Vec<Ranked>, pub by_day: Vec<DayTotal>, pub by_hour: Vec<u64> /* 24 */ }
pub struct Ranked { pub id: i64, pub name: String, pub plays: u32, pub listened_ms: u64, pub cover: Option<CoverId> }     pub struct DayTotal { pub day: i32 /* yyyymmdd, local */, pub listened_ms: u64 }
pub enum CoverData { Path(String), Bytes(Vec<u8>) }
pub struct DownloadItem { pub track: TrackId, pub version: VersionId, pub title: String, pub state: DownloadState, pub bytes_done: u64, pub bytes_total: Option<u64>, pub error: Option<CoreError> }
pub enum DownloadState { Queued, Running, Done, Failed, Paused }
```

- `SettingKey` variants are the keys in the table above in PascalCase (`PlaybackQualityWifi`); JSON uses the dotted name.
- `ThemeMode`, `Accent`, `ThemeTokens`, `HomeDoc`, `ArtState`: [06-home](06-home.md), [10-ui](10-ui.md). `ArtPreview`, `ArtProblem`: [06-home](06-home.md). `Action`, `EditOp`, `Skin`: [06-home](06-home.md). `Permission`, `WidgetSource`, `WidgetInfo`, `WidgetReview`, `WidgetFrame`, `WidgetCatalog`: [07-widgets](07-widgets.md). `Network`, `Battery`: [01-core](01-core.md#platform). `Problem`: [01-core](01-core.md#reading-documents).

## Inside `au-engine`

ENG-04 writes the router and an empty stub for **every** module below. A feature task then fills only its own folder. Nobody edits the router, and nothing waits for a feature that does not exist yet.

```rust
pub(crate) async fn handle(cx: &EngineCx, intent: …) -> Result<(), CoreError>;            // stub: Err(Unsupported), shown as a notice
pub(crate) async fn answer(cx: &EngineCx, q: Query) -> Result<QueryResult, CoreError>;    // stub: Err(Unsupported)
pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle>;                                 // listeners. The builder calls every start() once. Stub: None
```

| Module | Intents and queries | Listens to | Filled by |
|---|---|---|---|
| `handlers::playback`, `handlers::queue` | `Playback`, `Queue`, except the rows below; `Query::Queue` | audio events | ENG-05 |
| `handlers::queues` | `Queue`: `Switch`, `Create`, `Rename`, `Delete` | | ENG-02 |
| `handlers::practice` | `Playback`: `SetLoop`, `Sleep`, `StopAfterCurrent`. `Library`: `SetTrim` | position | ENG-14 |
| `handlers::automix` | function `plan(current, next) -> Option<MixPlan>`, asked before every preload. Stub: `None` | | DIS-06 |
| `policy` | function `choose(track, env) -> Option<Choice>`. `None`: no version can be played. Stub: the first version that is not `Missing`, original quality | network | ENG-09 |
| `session` | | playback, queue, `playback.dsp` | ENG-06 |
| `handlers::library`, `handlers::settings`, `query` | `Library`, `Settings: Set, Reset`, every query without its own row | | ENG-07 |
| `handlers::playlists` | `Playlist`, except `SaveSmart` | finished scans | ENG-11 |
| `handlers::discovery` | `Playlist: SaveSmart`, `TrackFilter::Rules`, `PlayTarget::Mix`, `Query::Mixes`, `Query::Waveform`; what plays when the queue ends and autoplay is on | queue end, analysis, `StreamArrived` | DIS-07, then DIS-05 |
| `handlers::sources` | `Source`, `Query`: `TestSource`, `SearchSource`, `RemoteCover` | network | ENG-08 |
| `handlers::downloads` | `Download`; function `local(version) -> Option<StreamSource>`, asked before a provider's `resolve`. Stub: `None` | network, `StreamStored` | ENG-10 |
| `handlers::scrobble` | `Settings: Login, Logout` | `PlayStarted`, `PlayEnded` | SRC-12 |
| `handlers::lyrics` | `Lyrics` | current track | ENG-12 |
| `handlers::theme` | `Theme` | current track | THM-04 |
| `handlers::home`, `handlers::widgets` | `Home`, `Widget`, `Query`: `ArtPreview`, `Lobby`, `ExportPack`, `WidgetCatalog`, `WidgetManifest`, `Blob` | every slice a mounted widget uses | ENG-13 |
| `handlers::sound` | `Sound`, `Query::Headphones` | output device | ENG-15 |
| `handlers::connect`, `handlers::together` | `Connect`; the room intents go to `together` | playback, queue | CON-03, CON-04 |
| `query::canvas` | `Query::Canvas`. Stub: `None` | | UIX-26 |

```rust
pub struct EngineBuilder { pub rt: Arc<dyn Runtime>, pub platform: Arc<dyn Platform>, pub files: Arc<dyn Files>, pub db: Option<Db>, pub net: Option<Arc<Net>>, pub audio: Arc<dyn AudioBackend>, pub factories: ProviderFactories, pub hooks: Hooks }
pub type ProviderFactories = BTreeMap<SourceKind, Arc<dyn ProviderFactory>>;
pub trait ProviderFactory: MaybeSend + MaybeSync { fn build(&self, cfg: SourceConfig, secret: Option<Secret>) -> Result<Arc<dyn MediaProvider>, CoreError>; }
pub struct Hooks { pub likes: Option<Arc<dyn LikeHook>>, pub reading: Option<Arc<dyn Readings>> }      // from LIB-11 and LYR-04, plugged in by `compose`. The traits: 05-store
impl Engine { pub fn shutdown(&self) -> BoxFut<'static, ()>; }                                          // stops listeners in reverse order and writes what waits, 2 s at most. Dropping only cancels

pub(crate) enum Event {                         // EngineCx::listen() -> mpsc::UnboundedReceiver<Event>
    PlayStarted { play: u64, track: TrackId, version: VersionId, at: UnixMs },
    PlayEnded { play: u64, track: TrackId, version: VersionId, started_at: UnixMs, heard_ms: u32 /* from the player (03-audio), added up when a play needed several loads */, completed: bool },
    QueueEnded, StreamArrived { track: TrackId, format: AudioFormat, path: String } /* also a smaller copy; open the file at once */, StreamStored { version: VersionId, path: String }, ScanFinished { source: SourceId }, TrackAnalysed { track: TrackId },
}
```

- Slices are for what is true now, events for what happened. Every listener gets every event, in order. History, scrobbling and sync live on events, because a slice may skip a value.
- A module keeps its state inside its own task. When it panics, it stays off until the app starts again, `SystemSlice.warnings` says so, and everything else goes on. No second start: what a half-finished module had in its hands is unknown.
- Removing a source or switching it off stops nothing that plays: the song goes on as long as its data lasts, and nothing new is loaded from there.

- Modules reach each other only through methods of `EngineCx`: `library()`, `plan`, `local`, `more`, `mix`, `matching`. When the other one is off or breaks over the question, the one who asked goes on without it.
- `start` calls `cx.listen()` itself, not inside its task: then no event of the first moment is missing. A listener ends by itself when `cx.stopping()` is ready. It has half a second to write what is not saved.
- `Engine::ready()` is over when every `cx.hold()` is dropped, after 2 s at the latest. A module that brings something back from last time takes one in its `start`, and the shell waits before it draws the first screen.
- While another device is controlled (`ConnectSlice.controlling`), all `Playback` and `Queue` intents and `Query::Queue` go to `handlers::connect`.
- The engine asks `Db::recovered()` when it starts, and `SystemSlice.warnings` keeps the answer until the next start.
- `EngineCx`, `Event`, `Library` and `Modules` are `pub` in the hidden module `spine`, so that the tests of a module can build an engine with others in the place of its neighbours. Nobody outside `au-engine` uses them.
- `pub(crate) trait Library { fn expand(&self, what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> /* stores `Remote` songs first */; fn track(&self, id: TrackId) -> BoxFut<'_, Result<Track, CoreError>>; }`: ENG-05 plays through it, ENG-07 implements it.
- `handlers::playback` offers `saved`, `bring_back` and `look_again` to other modules: whoever changes what comes next (`stop_after_current`, `sleep`, a trim, network, quality, autoplay) calls `look_again`. `reidentify` follows a joined or split song. Nobody else writes to the slices of the player (ADR-59).
- Texts of a module's notices are in `notices.en.ftl` in its own folder.
- `compose::{desktop, web, android}` build the parts and fill this struct. They are the only code that knows every crate.
- `EngineCx` gives handlers the slice publishers, `Db`, `Net`, `Files`, audio, runtime, platform, notices and a `Providers`. A handler makes its own workers from these.
