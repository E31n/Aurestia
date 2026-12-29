//! App data, library lists, actions and the widget catalogue.
#![cfg(test)]

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use au_contracts::audio::{AmbientLayer, DspSettings, EqCurve, OutputDevice, OutputKind};
use au_contracts::engine::{
    AlbumPage, ArtistPage, Bookmark, ConnectSlice, DayTotal, DeviceKind, DeviceProfile, DownloadIntent, DownloadItem,
    DownloadState, DownloadsSlice, EngineApi as _, EqOrigin, EqProfile, HomeIntent, HomeSlice, Intent, ItemOrigin,
    LibraryIntent, LibrarySlice, LyricsIntent, LyricsSlice, MixCard, MixKind, PeerDevice, Person, PlayStatus,
    PlayTarget, PlaybackIntent, PlaybackSlice, PlaylistIntent, Quality, Query, QueryResult, QueueIntent, QueueItem,
    QueueSlice, QueueSummary, Ranked, RecentItem, RepeatMode, RoomState, SearchHits, ShuffleMode, SleepMode,
    SleepState, Slices, SmartRules, SoundSlice, SourceIntent, SourceState, SourceStatus, SourcesSlice, Start,
    StatsReport, SystemSlice, SystemWarning, ThemeIntent, ThemeSlice, TrackFilter, TrackPage, TrackSort, TrackSortKey,
    UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{Accent, Action, ArtRef, ArtState, PresetSummary};
use au_contracts::ids::{
    AlbumId, ArtistId, BookmarkId, CoverId, EqProfileId, PlaylistId, PresetId, QueueId, SourceId, TrackId, VersionId,
};
use au_contracts::lyrics::{LyricLayers, LyricLine, LyricsDoc, LyricsOrigin, LyricsState, SyncLevel, Voice};
use au_contracts::model::{
    Album, AlbumRef, Artist, ArtistRef, AudioFormat, Availability, Codec, MusicalKey, Playlist, PlaylistKind,
    ReplayGain, SyncState, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::platform::{Battery, Network, Private};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::theme::{Rgba, ThemeMode, ThemeTokens};
use au_contracts::widget::Permission;
use au_testkit::FakeEngine;
use au_widgets::catalog::{
    ActionError, AppData, DataFrom, DataPick, DataSort, DataSpec, ITEM_FIELDS, IdRef, LIST_FILTERS, MAX_LIST_LIMIT,
    Resolved, catalog, list, needs, resolve, topic,
};
use serde_json::{Value, json};

/// UTC is still the 25th here; the local date with +120 minutes is the 26th.
const NOW_MS: i64 = 1_798_241_400_000;
const MONO_MS: u64 = 1_010_000;
const OFFSET_MIN: i32 = 120;
const POSITION_MS: u32 = 112_500;

struct TrackSeed<'a> {
    id: i64,
    title: &'a str,
    artist: &'a str,
    artist_id: i64,
    album: Option<(&'a str, i64)>,
    year: Option<u16>,
    genre: &'a str,
    duration_ms: u32,
    cover: Option<i64>,
    liked: bool,
    rating: Option<u8>,
    play_count: u32,
    last_played: Option<i64>,
    added: i64,
    source: i64,
}

impl<'a> From<TrackSeed<'a>> for Track {
    fn from(seed: TrackSeed<'a>) -> Self {
        let album = seed.album.map(|(title, id)| AlbumRef {
            id: AlbumId(id),
            title: title.to_string(),
        });
        let format = AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: None,
        };
        Self {
            id: TrackId(seed.id),
            title: seed.title.to_string(),
            artists: vec![ArtistRef {
                id: ArtistId(seed.artist_id),
                name: seed.artist.to_string(),
            }],
            album: album.clone(),
            disc_no: Some(1),
            track_no: Some(1),
            year: seed.year,
            genres: vec![seed.genre.to_string()],
            duration_ms: seed.duration_ms,
            cover: seed.cover.map(CoverId),
            versions: vec![TrackVersion {
                id: VersionId(seed.id),
                source: SourceId(seed.source),
                item: format!("secret/path/{}.flac", seed.id),
                title: seed.title.to_string(),
                album,
                format,
                size_bytes: Some(1024),
                availability: Availability::Local,
                gain: ReplayGain::default(),
            }],
            state: TrackState {
                liked: seed.liked,
                rating: seed.rating,
                play_count: seed.play_count,
                skip_count: 0,
                last_played_at: seed.last_played,
                added_at: seed.added,
            },
            trim: Trim::default(),
            bpm: Some(120.0),
            key: Some(MusicalKey {
                pitch_class: 0,
                minor: false,
            }),
        }
    }
}

fn full_tracks() -> Vec<Track> {
    let mut first: Track = TrackSeed {
        id: 10,
        title: "First Light",
        artist: "Nova Kei",
        artist_id: 1,
        album: Some(("Single", 2)),
        year: Some(2026),
        genre: "Jazz",
        duration_ms: 261_000,
        cover: Some(101),
        liked: true,
        rating: Some(4),
        play_count: 12,
        last_played: Some(1_798_200_000_000),
        added: 1_797_000_000_000,
        source: 7,
    }
    .into();
    let second_title = first.title.clone();
    let second_album = first.album.clone();
    first.versions.push(TrackVersion {
        id: VersionId(20),
        source: SourceId(8),
        item: "SECRETTOKEN/stream.mp3".to_string(),
        title: second_title,
        album: second_album,
        format: AudioFormat {
            codec: Codec::Mp3,
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(320),
        },
        size_bytes: Some(2048),
        availability: Availability::Online,
        gain: ReplayGain::default(),
    });
    vec![
        first,
        TrackSeed {
            id: 11,
            title: "Amber Rooms",
            artist: "The Midnight Ensemble",
            artist_id: 9,
            album: Some(("Night Stories", 4)),
            year: Some(2024),
            genre: "Pop",
            duration_ms: 200_000,
            cover: Some(102),
            liked: false,
            rating: Some(2),
            play_count: 5,
            last_played: Some(1_798_100_000_000),
            added: 1_796_000_000_000,
            source: 7,
        }
        .into(),
        TrackSeed {
            id: 12,
            title: "Bright Side",
            artist: "Nova Kei",
            artist_id: 1,
            album: Some(("Single", 2)),
            year: Some(2022),
            genre: "Jazz",
            duration_ms: 240_000,
            cover: None,
            liked: true,
            rating: None,
            play_count: 20,
            last_played: Some(1_797_800_000_000),
            added: 1_795_000_000_000,
            source: 8,
        }
        .into(),
        TrackSeed {
            id: 13,
            title: "Cinder",
            artist: "Other",
            artist_id: 12,
            album: Some(("Elsewhere", 5)),
            year: Some(2020),
            genre: "Ambient",
            duration_ms: 180_000,
            cover: Some(104),
            liked: false,
            rating: Some(5),
            play_count: 1,
            last_played: None,
            added: 1_794_000_000_000,
            source: 7,
        }
        .into(),
    ]
}

fn full_albums() -> Vec<Album> {
    vec![
        Album {
            id: AlbumId(2),
            title: "Single".to_string(),
            artist: Some(ArtistRef {
                id: ArtistId(1),
                name: "Nova Kei".to_string(),
            }),
            year: Some(2026),
            cover: Some(CoverId(101)),
            track_count: 2,
            duration_ms: 501_000,
            compilation: false,
            added_at: 1_797_000_000_000,
        },
        Album {
            id: AlbumId(4),
            title: "Night Stories".to_string(),
            artist: Some(ArtistRef {
                id: ArtistId(9),
                name: "The Midnight Ensemble".to_string(),
            }),
            year: Some(2024),
            cover: Some(CoverId(102)),
            track_count: 1,
            duration_ms: 200_000,
            compilation: false,
            added_at: 1_796_000_000_000,
        },
    ]
}

fn full_artists() -> Vec<Artist> {
    vec![
        Artist {
            id: ArtistId(1),
            name: "Nova Kei".to_string(),
            album_count: 1,
            track_count: 2,
            cover: Some(CoverId(101)),
        },
        Artist {
            id: ArtistId(9),
            name: "The Midnight Ensemble".to_string(),
            album_count: 1,
            track_count: 1,
            cover: Some(CoverId(102)),
        },
    ]
}

fn full_playlists() -> Vec<Playlist> {
    vec![Playlist {
        id: PlaylistId(3),
        name: "Morning Mix".to_string(),
        kind: PlaylistKind::Manual,
        track_count: 2,
        duration_ms: 441_000,
        cover: Some(CoverId(103)),
        source: None,
        sync: SyncState::LocalOnly,
        updated_at: 1_798_000_000_000,
        rules: None,
    }]
}

fn full_bookmarks() -> Vec<Bookmark> {
    vec![Bookmark {
        id: BookmarkId(5),
        track: TrackId(10),
        start_ms: 1_000,
        end_ms: Some(5_000),
        label: "Chorus".to_string(),
        note: String::new(),
        created_at: 1_798_200_000_000,
    }]
}

fn full_mixes() -> Vec<MixCard> {
    vec![MixCard {
        kind: MixKind::MostPlayed,
        because: None,
        covers: vec![CoverId(101)],
        count: 7,
    }]
}

fn full_recent(first: &Track) -> Vec<RecentItem> {
    vec![RecentItem {
        at: 1_798_200_000_000,
        album: None,
        track: Some(first.clone()),
    }]
}

fn lyrics_doc() -> LyricsDoc {
    let lines = (0..6)
        .map(|index| LyricLine {
            start_ms: index * 30_000,
            end_ms: (index + 1) * 30_000,
            text: format!("Line {}", index + 1),
            words: Vec::new(),
            voice: Voice::Main,
            ruby: Vec::new(),
            romanized: Some(format!("Romaji {}", index + 1)),
            translation: Some(format!("Translation {}", index + 1)),
        })
        .collect();
    LyricsDoc {
        origin: LyricsOrigin::Lrclib,
        sync: SyncLevel::Word,
        lang: Some("en".to_string()),
        lines,
        credits: Vec::new(),
    }
}

fn full_stats() -> StatsReport {
    let mut by_hour = vec![0u64; 24];
    by_hour[14] = 1_200_000;
    StatsReport {
        plays: 12,
        listened_ms: 3_600_000,
        streak_days: 4,
        discovered: 2,
        top_tracks: vec![Ranked {
            id: 10,
            name: "First Light".to_string(),
            plays: 5,
            listened_ms: 300_000,
            cover: Some(CoverId(101)),
        }],
        top_artists: vec![Ranked {
            id: 1,
            name: "Nova Kei".to_string(),
            plays: 5,
            listened_ms: 300_000,
            cover: Some(CoverId(101)),
        }],
        top_albums: vec![Ranked {
            id: 2,
            name: "Single".to_string(),
            plays: 5,
            listened_ms: 300_000,
            cover: Some(CoverId(101)),
        }],
        by_day: vec![
            DayTotal {
                day: 20_261_220,
                listened_ms: 300_000,
            },
            DayTotal {
                day: 20_261_226,
                listened_ms: 600_000,
            },
        ],
        by_hour,
    }
}

fn full_tokens() -> ThemeTokens {
    ThemeTokens {
        background: Rgba(0x101010ff),
        surface: Rgba(0x181818ff),
        ink: Rgba(0xf6f7faff),
        accent: Rgba(0xe9b44cff),
        ..ThemeTokens::default()
    }
}

fn private_sources() -> SourcesSlice {
    SourcesSlice {
        sources: vec![
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(7),
                    kind: SourceKind::Local,
                    name: "Studio".to_string(),
                    enabled: true,
                    priority: 0,
                    base_url: Some("https://secret.internal.example/api?token=TOKEN".to_string()),
                    username: Some("alice".to_string()),
                    options: json!({"password": "hunter2", "path": "C:\\Users\\alice\\music"}),
                },
                state: SourceState::Idle,
                tracks: 3240,
                last_sync_at: Some(1_798_200_000_000),
                capabilities: Capabilities::all(),
            },
            SourceStatus {
                config: SourceConfig {
                    id: SourceId(8),
                    kind: SourceKind::Subsonic,
                    name: "Cabin".to_string(),
                    enabled: true,
                    priority: 1,
                    base_url: Some("http://10.0.0.5:4533".to_string()),
                    username: Some("bob".to_string()),
                    options: json!({"token": "SECRETTOKEN"}),
                },
                state: SourceState::Failed {
                    error: CoreError::new(
                        ErrorCode::Offline,
                        "GET https://secret.internal.example for alice failed TOKEN",
                    ),
                },
                tracks: 0,
                last_sync_at: None,
                capabilities: Capabilities::default(),
            },
        ],
        ..Default::default()
    }
}

struct TestApp {
    engine: Arc<FakeEngine>,
    stats: StatsReport,
    now_ms: i64,
    mono_ms: u64,
    offset_min: i32,
    asks: Mutex<Vec<Query>>,
    tracks: Vec<Track>,
    albums: Vec<Album>,
    artists: Vec<Artist>,
    playlists: Vec<Playlist>,
    bookmarks: Vec<Bookmark>,
    mixes: Vec<MixCard>,
    recent: Vec<RecentItem>,
}

impl TestApp {
    fn answer(&self, query: &Query) -> Result<QueryResult, CoreError> {
        match query {
            Query::Tracks { filter, .. } => {
                let items: Vec<Track> = self
                    .tracks
                    .iter()
                    .filter(|track| matches_filter(track, filter))
                    .cloned()
                    .collect();
                let total = count(&items);
                Ok(QueryResult::Tracks(TrackPage {
                    items,
                    total,
                    offset: 0,
                }))
            }
            Query::Albums { .. } => {
                let total = count(&self.albums);
                Ok(QueryResult::Albums(AlbumPage {
                    items: self.albums.clone(),
                    total,
                    offset: 0,
                }))
            }
            Query::Artists { .. } => {
                let total = count(&self.artists);
                Ok(QueryResult::Artists(ArtistPage {
                    items: self.artists.clone(),
                    total,
                    offset: 0,
                }))
            }
            Query::Playlists => Ok(QueryResult::Playlists(self.playlists.clone())),
            Query::PlaylistItems { id, .. } => {
                let items: Vec<Track> = if id.0 == 3 {
                    self.tracks
                        .iter()
                        .filter(|track| matches!(track.id.0, 10 | 12))
                        .cloned()
                        .collect()
                } else {
                    Vec::new()
                };
                let total = count(&items);
                Ok(QueryResult::Tracks(TrackPage {
                    items,
                    total,
                    offset: 0,
                }))
            }
            Query::Search { text, .. } => Ok(QueryResult::Search(self.search(text))),
            Query::Recent { .. } => Ok(QueryResult::Recent(self.recent.clone())),
            Query::Mixes => Ok(QueryResult::Mixes(self.mixes.clone())),
            Query::Bookmarks { track } => {
                let items: Vec<Bookmark> = self
                    .bookmarks
                    .iter()
                    .filter(|bookmark| track.is_none() || *track == Some(bookmark.track))
                    .cloned()
                    .collect();
                Ok(QueryResult::Bookmarks(items))
            }
            _ => Err(CoreError::new(ErrorCode::Unsupported, "no test answer")),
        }
    }

    fn search(&self, text: &str) -> SearchHits {
        let needle = text.trim().to_lowercase();
        let has = |value: &str| value.to_lowercase().contains(&needle);
        SearchHits {
            tracks: self
                .tracks
                .iter()
                .filter(|track| {
                    has(&track.title)
                        || track.artists.iter().any(|artist| has(&artist.name))
                        || track.album.as_ref().is_some_and(|album| has(&album.title))
                })
                .cloned()
                .collect(),
            albums: self.albums.iter().filter(|album| has(&album.title)).cloned().collect(),
            artists: self
                .artists
                .iter()
                .filter(|artist| has(&artist.name))
                .cloned()
                .collect(),
            playlists: self
                .playlists
                .iter()
                .filter(|playlist| has(&playlist.name))
                .cloned()
                .collect(),
            lyrics: Vec::new(),
        }
    }
}

impl AppData for TestApp {
    fn slices(&self) -> &Slices {
        self.engine.slices()
    }

    fn query(&self, q: Query) -> au_contracts::rt::BoxFut<'static, Result<QueryResult, CoreError>> {
        self.asks.lock().expect("asks lock").push(q.clone());
        let answer = self.answer(&q);
        Box::pin(std::future::ready(answer))
    }

    fn art(&self, _art: &ArtRef) -> ArtState {
        ArtState::Loading {
            fallback: "dawn-relay".to_string(),
        }
    }

    fn unix_ms(&self) -> i64 {
        self.now_ms
    }

    fn mono_ms(&self) -> u64 {
        self.mono_ms
    }

    fn utc_offset_min(&self, _at: i64) -> i32 {
        self.offset_min
    }

    fn stats(&self) -> StatsReport {
        self.stats.clone()
    }
}

fn count<T>(items: &[T]) -> u32 {
    u32::try_from(items.len()).unwrap_or(u32::MAX)
}

fn matches_filter(track: &Track, filter: &TrackFilter) -> bool {
    match filter {
        TrackFilter::All => true,
        TrackFilter::Liked => track.state.liked,
        TrackFilter::Album(id) => track.album.as_ref().is_some_and(|album| album.id == *id),
        TrackFilter::Artist(id) => track.artists.iter().any(|artist| artist.id == *id),
        TrackFilter::Genre(genre) => track.genres.iter().any(|track_genre| track_genre == genre),
        TrackFilter::Source(id) => track.versions.iter().any(|version| version.source == *id),
        TrackFilter::Rules(_) => true,
        _ => true,
    }
}

fn full_app() -> TestApp {
    let engine = FakeEngine::new();
    let tracks = full_tracks();
    let first = tracks[0].clone();
    let format = AudioFormat {
        codec: Codec::Flac,
        sample_rate_hz: Some(96_000),
        bit_depth: Some(24),
        channels: Some(2),
        bitrate_kbps: Some(2914),
    };
    engine.set_playback(PlaybackSlice {
        status: PlayStatus::Playing,
        play: 7,
        track: Some(first.clone()),
        version: Some(VersionId(10)),
        format: Some(format),
        position_ms: 100_000,
        at_mono_ms: 1_000_000,
        duration_ms: 261_000,
        dsp: DspSettings {
            volume: 0.65,
            muted: false,
            speed: 1.25,
            pitch_semitones: 0.0,
            crossfade_ms: 4_000,
            eq: Some(EqCurve::flat()),
            ..DspSettings::default()
        },
        sleep: Some(SleepState {
            mode: SleepMode::After { minutes: 30 },
            ends_at_mono_ms: Some(2_800_000),
        }),
        output: Some(OutputDevice {
            key: "bt:AA:BB".to_string(),
            name: "Alice's AirPods".to_string(),
            kind: OutputKind::Headphones,
            is_default: true,
            sample_rate_hz: Some(48_000),
        }),
        ambient: vec![AmbientLayer {
            sound: "rain".to_string(),
            volume: 0.4,
        }],
        ..PlaybackSlice::default()
    });
    engine.set_queue(QueueSlice {
        active: QueueId(5),
        queues: vec![
            QueueSummary {
                id: QueueId(5),
                name: "Main".to_string(),
                icon: "playlist".to_string(),
                count: 6,
                current_title: Some("First Light".to_string()),
                position_ms: 0,
                speed: 1.0,
            },
            QueueSummary {
                id: QueueId(6),
                name: "Ideas".to_string(),
                icon: "sparkles".to_string(),
                count: 3,
                current_title: None,
                position_ms: 0,
                speed: 1.0,
            },
        ],
        count: 6,
        current: Some(QueueItem {
            ordinal: 11,
            track: TrackId(10),
            title: "First Light".to_string(),
            artist: "Nova Kei".to_string(),
            cover: Some(CoverId(101)),
            duration_ms: 261_000,
            origin: ItemOrigin::Context,
        }),
        place: Some(1),
        next: vec![
            QueueItem {
                ordinal: 12,
                track: TrackId(10),
                title: "First Light".to_string(),
                artist: "Nova Kei".to_string(),
                cover: Some(CoverId(101)),
                duration_ms: 261_000,
                origin: ItemOrigin::Context,
            },
            QueueItem {
                ordinal: 13,
                track: TrackId(10),
                title: "First Light".to_string(),
                artist: "Nova Kei".to_string(),
                cover: Some(CoverId(101)),
                duration_ms: 261_000,
                origin: ItemOrigin::UserNext,
            },
        ],
        after_current_ms: 400_000,
        shuffle: ShuffleMode::Tracks,
        repeat: RepeatMode::All,
        revision: 9,
    });
    engine.set_library(LibrarySlice {
        tracks: 3240,
        albums: 210,
        artists: 90,
        total_ms: 442_800_000,
        analysed: 120,
        revision: 3,
    });
    engine.set_lyrics(LyricsSlice {
        track: Some(TrackId(10)),
        state: LyricsState::Ready,
        doc: Some(Arc::new(lyrics_doc())),
        choices: Vec::new(),
        offset_ms: 0,
        layers: LyricLayers {
            reading: true,
            romanized: true,
            translation: true,
        },
        ..LyricsSlice::default()
    });
    engine.set_theme(ThemeSlice {
        mode: ThemeMode::Dark,
        accent: Accent::Auto,
        tokens: Arc::new(full_tokens()),
        contrast: 0,
        reduce_motion: false,
        backdrop: None,
    });
    engine.set_home(HomeSlice {
        presets: vec![
            PresetSummary {
                id: PresetId(1),
                name: "Dawn".to_string(),
                builtin: true,
                active: false,
                skin: "aurestia.signal".to_string(),
            },
            PresetSummary {
                id: PresetId(2),
                name: "Night".to_string(),
                builtin: false,
                active: true,
                skin: "user.night".to_string(),
            },
        ],
        ..HomeSlice::default()
    });
    engine.set_sources(private_sources());
    engine.set_downloads(DownloadsSlice {
        items: vec![
            DownloadItem {
                track: TrackId(10),
                version: VersionId(10),
                title: "First Light".to_string(),
                state: DownloadState::Running,
                bytes_done: 500,
                bytes_total: Some(1_000),
                error: Some(CoreError::new(
                    ErrorCode::Internal,
                    "writing C:\\Users\\alice\\secret failed with TOKEN",
                )),
            },
            DownloadItem {
                track: TrackId(11),
                version: VersionId(11),
                title: "Amber Rooms".to_string(),
                state: DownloadState::Done,
                bytes_done: 1_000,
                bytes_total: Some(1_000),
                error: None,
            },
        ],
        used_bytes: 4_096,
        cache_bytes: 1_024,
        cache_limit: 8_192,
        free_bytes: Some(100_000),
        paused: false,
    });
    engine.set_sound(SoundSlice {
        eq_profiles: vec![
            EqProfile {
                id: EqProfileId(3),
                name: "Flat".to_string(),
                origin: EqOrigin::Builtin,
                curve: EqCurve::flat(),
            },
            EqProfile {
                id: EqProfileId(4),
                name: "Warm".to_string(),
                origin: EqOrigin::User,
                curve: EqCurve::flat(),
            },
        ],
        devices: vec![DeviceProfile {
            device: "bt:AA:BB".to_string(),
            name: "Alice's AirPods".to_string(),
            eq: Some(EqProfileId(3)),
            gain_mode: None,
            quality: None,
            volume: None,
        }],
        active_eq: Some(EqProfileId(3)),
    });
    engine.set_system(SystemSlice {
        network: Network::Unmetered,
        battery: Some(Battery {
            percent: 80,
            charging: false,
        }),
        version: "0.1.0".to_string(),
        warnings: vec![SystemWarning::PartFailed {
            name: "secret/component".to_string(),
        }],
    });
    engine.set_connect(ConnectSlice {
        devices: vec![PeerDevice {
            id: "bt:AA:BB".to_string(),
            name: "Alice's Phone".to_string(),
            kind: DeviceKind::Phone,
            online: true,
            playing: None,
        }],
        controlling: Some("Alice's Phone".to_string()),
        pair_link: Some(Private::new("https://secret.internal.example/join?token=TOKEN")),
        room: Some(RoomState {
            name: "Alice's room".to_string(),
            link: Private::new("https://secret.internal.example/room?token=TOKEN"),
            people: vec![Person {
                id: "alice".to_string(),
                name: "Alice".to_string(),
                host: true,
                me: true,
            }],
            guests_can_add: false,
            share_audio: false,
        }),
        ..ConnectSlice::default()
    });
    TestApp {
        engine,
        stats: full_stats(),
        now_ms: NOW_MS,
        mono_ms: MONO_MS,
        offset_min: OFFSET_MIN,
        asks: Mutex::new(Vec::new()),
        recent: full_recent(&first),
        tracks,
        albums: full_albums(),
        artists: full_artists(),
        playlists: full_playlists(),
        bookmarks: full_bookmarks(),
        mixes: full_mixes(),
    }
}

fn empty_app() -> TestApp {
    TestApp {
        engine: FakeEngine::new(),
        stats: StatsReport::default(),
        now_ms: NOW_MS,
        mono_ms: 0,
        offset_min: OFFSET_MIN,
        asks: Mutex::new(Vec::new()),
        tracks: Vec::new(),
        albums: Vec::new(),
        artists: Vec::new(),
        playlists: Vec::new(),
        bookmarks: Vec::new(),
        mixes: Vec::new(),
        recent: Vec::new(),
    }
}

fn contract_text() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plan/contracts/07-widgets.md");
    std::fs::read_to_string(path).expect("07-widgets.md is readable")
}

fn cells(line: &str) -> Vec<&str> {
    line.trim().trim_matches('|').split('|').map(str::trim).collect()
}

fn is_separator(line: &str) -> bool {
    line.trim()
        .trim_matches('|')
        .chars()
        .all(|ch| matches!(ch, '-' | ':' | '|' | ' '))
}

fn section<'a>(doc: &'a str, heading: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in doc.lines() {
        if line.starts_with("## ") {
            inside = line.trim() == heading;
            continue;
        }
        if inside {
            out.push(line);
        }
    }
    out
}

fn tables<'a>(lines: &[&'a str]) -> Vec<Vec<Vec<&'a str>>> {
    let mut tables: Vec<Vec<Vec<&str>>> = Vec::new();
    let mut current: Option<Vec<Vec<&str>>> = None;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with('|') {
            if is_separator(trimmed) {
                continue;
            }
            current.get_or_insert_with(Vec::new).push(cells(trimmed));
        } else if let Some(table) = current.take()
            && table.len() > 1
        {
            tables.push(table);
        }
    }
    if let Some(table) = current
        && table.len() > 1
    {
        tables.push(table);
    }
    tables
}

fn backticks_outside_parens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '`' {
            let mut token = String::new();
            let mut closed = false;
            for inner in chars.by_ref() {
                if inner == '`' {
                    closed = true;
                    break;
                }
                token.push(inner);
            }
            if closed && depth == 0 {
                out.push(token);
            }
            continue;
        }
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    out
}

fn action_names_of(cell: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for token in backticks_outside_parens(cell) {
        if let Some(rest) = token.strip_prefix('.') {
            let base = names.last().expect("a shorthand follows a full name");
            let prefix = base
                .rsplit_once('.')
                .map_or(String::new(), |(prefix, _)| format!("{prefix}."));
            names.push(format!("{prefix}{rest}"));
        } else {
            names.push(token);
        }
    }
    names
}

fn rows_of(table: &[Vec<String>]) -> Vec<Vec<String>> {
    table.iter().skip(1).cloned().collect()
}

fn table_strings(table: &[Vec<&str>]) -> Vec<Vec<String>> {
    table
        .iter()
        .map(|row| row.iter().map(|cell| (*cell).to_string()).collect())
        .collect()
}

/// The first two cells of each row.
type Rows = Vec<(String, String)>;

fn topic_table() -> (Rows, Rows, String) {
    let doc = contract_text();
    let lines = section(&doc, "## App data");
    let all = tables(&lines);
    let app_table = table_strings(&all[0]);
    let list_table = table_strings(&all[1]);
    let item_fields = lines
        .iter()
        .find(|line| line.starts_with("Items have "))
        .map(|line| backticks_outside_parens(line))
        .unwrap_or_default();
    (
        rows_of(&app_table)
            .into_iter()
            .map(|row| (row[0].clone(), row[1].clone()))
            .collect(),
        rows_of(&list_table)
            .into_iter()
            .map(|row| (row[0].clone(), row[1].clone()))
            .collect(),
        item_fields.join(" "),
    )
}

fn strip_ticks(text: &str) -> String {
    text.trim_matches('`').to_string()
}

#[test]
fn contract_tables_match_the_catalogue() {
    let app = full_app();
    let catalogue = catalog(&app);
    let (topics, lists, item_fields) = topic_table();

    for (topic_name, values) in &topics {
        let name = strip_ticks(topic_name);
        if name == "config" {
            assert!(catalogue.data.iter().any(|entry| entry.path.as_str() == "config"));
            continue;
        }
        if name == "theme" {
            let tokens = topic("theme", &app).expect("theme topic");
            let mut expected: Vec<String> = tokens
                .as_object()
                .expect("theme is an object")
                .keys()
                .map(|key| format!("theme.{key}"))
                .collect();
            expected.sort();
            let mut actual: Vec<String> = catalogue
                .data
                .iter()
                .filter(|entry| entry.path.starts_with("theme."))
                .map(|entry| entry.path.clone())
                .collect();
            actual.sort();
            assert_eq!(actual, expected, "every colour token is in the catalogue");
            continue;
        }
        let fields = backticks_outside_parens(values);
        let mut expected: Vec<String> = fields.into_iter().map(|field| format!("{name}.{field}")).collect();
        expected.sort();
        let mut actual: Vec<String> = catalogue
            .data
            .iter()
            .filter(|entry| entry.path.starts_with(&format!("{name}.")))
            .map(|entry| entry.path.clone())
            .collect();
        actual.sort();
        assert_eq!(actual, expected, "catalogue data for {name}");
    }

    let list_rows: std::collections::BTreeMap<String, String> = lists.into_iter().collect();
    let from_values = backticks_outside_parens(&list_rows["`from`"]);
    let our_from: Vec<String> = DataFrom::ALL
        .iter()
        .map(|from| {
            serde_json::to_value(from)
                .expect("serializable")
                .as_str()
                .expect("text")
                .to_string()
        })
        .collect();
    assert_eq!(from_values, our_from);
    let filter_values = backticks_outside_parens(&list_rows["filters"]);
    assert_eq!(
        filter_values,
        LIST_FILTERS.iter().map(|key| (*key).to_string()).collect::<Vec<_>>()
    );
    let sort_values = backticks_outside_parens(&list_rows["`sort`"]);
    let our_sort: Vec<String> = DataSort::ALL
        .iter()
        .map(|sort| {
            serde_json::to_value(sort)
                .expect("serializable")
                .as_str()
                .expect("text")
                .to_string()
        })
        .collect();
    assert_eq!(sort_values, our_sort);
    let pick_values = backticks_outside_parens(&list_rows["`pick`"]);
    assert_eq!(pick_values, vec!["daily".to_string()]);
    let limit_row = &list_rows["`limit`"];
    assert!(limit_row.contains(&MAX_LIST_LIMIT.to_string()));
    let fields: Vec<String> = item_fields.split(' ').map(str::to_string).collect();
    assert_eq!(
        fields,
        ITEM_FIELDS.iter().map(|field| (*field).to_string()).collect::<Vec<_>>()
    );

    let contract = contract_text();
    let actions_lines = section(&contract, "## Actions");
    let actions_table = table_strings(&tables(&actions_lines)[0]);
    let mut action_names = Vec::new();
    for row in rows_of(&actions_table) {
        let names = action_names_of(&row[0]);
        let mut args: BTreeSet<String> = backticks_outside_parens(&row[1]).into_iter().collect();
        if args.contains("queue.play") {
            for key in [
                "track", "album", "artist", "playlist", "folder", "mix", "liked", "list", "start", "shuffle",
            ] {
                args.insert(key.to_string());
            }
        }
        let permission = backticks_outside_parens(&row[2]);
        for name in names {
            let entry = catalogue
                .actions
                .iter()
                .find(|action| action.name == name)
                .unwrap_or_else(|| panic!("catalogue has action {name}"));
            assert!(!entry.label.is_empty(), "label of {name}");
            let needs = serde_json::to_value(&entry.needs).expect("permission serializes");
            let needs = needs.as_str().expect("permission is one string");
            if name == "app.command" {
                assert!(permission.is_empty(), "the table says the command names the permission");
                assert_eq!(needs, "do:app", "the catalogue still needs one permission");
            } else {
                assert_eq!(
                    Some(needs.to_string()),
                    permission.first().cloned(),
                    "permission of {name}"
                );
            }
            for arg in &entry.args {
                assert!(
                    args.contains(&arg.key),
                    "argument {} of {name} is in the table",
                    arg.key
                );
            }
            action_names.push(name);
        }
    }
    let catalogue_names: Vec<String> = catalogue.actions.iter().map(|action| action.name.clone()).collect();
    assert_eq!(catalogue_names, action_names);
    for entry in &catalogue.actions {
        assert!(!entry.args.iter().any(|arg| arg.label.is_empty()));
    }
}

#[test]
fn every_value_of_the_table_exists() {
    let full = full_app();
    let empty = empty_app();
    let (topics, _, _) = topic_table();
    let nullable = [("playing", "cover"), ("playing", "track"), ("system", "battery")];
    for (topic_name, values) in &topics {
        let name = strip_ticks(topic_name);
        if name == "config" || name == "size" {
            assert!(topic(&name, &full).is_none(), "{name} belongs to the tile");
            assert!(topic(&name, &empty).is_none(), "{name} belongs to the tile");
            continue;
        }
        let full_value = topic(&name, &full).unwrap_or_else(|| panic!("topic {name}"));
        let empty_value = topic(&name, &empty).unwrap_or_else(|| panic!("topic {name} when empty"));
        let full_fields = full_value.as_object().expect("a topic is an object");
        let empty_fields = empty_value.as_object().expect("a topic is an object");
        let mut expected: Vec<String> = if name == "theme" {
            full_fields.keys().cloned().collect()
        } else {
            backticks_outside_parens(values)
        };
        if name == "library" {
            expected.retain(|field| matches!(field.as_str(), "tracks" | "albums" | "artists" | "hours"));
        }
        expected.sort();
        let mut full_keys: Vec<String> = full_fields.keys().cloned().collect();
        full_keys.sort();
        let mut empty_keys: Vec<String> = empty_fields.keys().cloned().collect();
        empty_keys.sort();
        assert_eq!(full_keys, expected, "fields of {name}");
        assert_eq!(empty_keys, expected, "fields of {name} when empty");
        for field in &expected {
            let full_field = full_fields.get(field.as_str()).expect("full field");
            let empty_field = empty_fields.get(field.as_str()).expect("empty field");
            assert!(!full_field.is_null(), "{name}.{field} has a value with a full library");
            let may_be_null = nullable.contains(&(name.as_str(), field.as_str()));
            if !may_be_null {
                assert_eq!(
                    std::mem::discriminant(empty_field),
                    std::mem::discriminant(full_field),
                    "{name}.{field} keeps its type when empty"
                );
            } else {
                assert!(empty_field.is_null(), "{name}.{field} is null when empty");
            }
        }
    }

    let playing = topic("playing", &full).expect("playing");
    assert_eq!(playing["active"], json!(true));
    assert_eq!(playing["status"], json!("playing"));
    assert_eq!(playing["title"], json!("First Light"));
    assert_eq!(playing["artist"], json!("Nova Kei"));
    assert_eq!(playing["album"], json!("Single"));
    assert_eq!(playing["cover"], json!(101));
    assert_eq!(playing["track"], json!(10));
    assert_eq!(playing["liked"], json!(true));
    assert_eq!(playing["rating"], json!(4));
    assert_eq!(playing["position"], json!(112.5));
    assert_eq!(playing["duration"], json!(261.0));
    assert_eq!(playing["left"], json!(148.5));
    let progress = playing["progress"].as_f64().expect("progress");
    assert!((progress - 112_500.0 / 261_000.0).abs() < 1e-9);
    assert_eq!(playing["format"], json!("FLAC / 24 bit / 96 kHz / 2 914 kbps"));
    assert_eq!(playing["source"], json!("Studio"));
    assert_eq!(playing["speed"], json!(1.25));

    let queue = topic("queue", &full).expect("queue");
    assert_eq!(queue["name"], json!("Main"));
    assert_eq!(queue["count"], json!(6));
    assert_eq!(queue["left"], json!(4));
    assert_eq!(queue["leftTime"], json!(400.0));
    assert_eq!(queue["shuffle"], json!("tracks"));
    assert_eq!(queue["repeat"], json!("all"));
    assert_eq!(queue["next"].as_array().expect("next").len(), 2);
    assert_eq!(queue["all"].as_array().expect("all").len(), 2);
    assert_eq!(queue["all"][1]["title"], json!(""));

    let lyrics = topic("lyrics", &full).expect("lyrics");
    assert_eq!(lyrics["state"], json!("ready"));
    assert_eq!(lyrics["line"], json!("Line 4"));
    assert_eq!(lyrics["next"], json!("Line 5"));
    assert_eq!(lyrics["translation"], json!("Translation 4"));
    assert_eq!(lyrics["romanized"], json!("Romaji 4"));
    assert_eq!(lyrics["lines"].as_array().expect("lines").len(), 5);
    assert_eq!(lyrics["lines"][2]["active"], json!(true));

    let library = topic("library", &full).expect("library");
    assert_eq!(library["tracks"], json!(3240));
    assert_eq!(library["albums"], json!(210));
    assert_eq!(library["artists"], json!(90));
    assert_eq!(library["hours"], json!(123.0));

    let stats = topic("stats", &full).expect("stats");
    assert_eq!(stats["today"], json!(10.0));
    assert_eq!(stats["week"], json!(15.0));
    assert_eq!(stats["streak"], json!(4));
    assert_eq!(stats["plays"], json!(12));
    assert_eq!(stats["days"].as_array().expect("days").len(), 28);
    assert_eq!(stats["days"][21], json!(5.0));
    assert_eq!(stats["days"][27], json!(10.0));
    assert_eq!(stats["hours"].as_array().expect("hours").len(), 24);
    assert_eq!(stats["hours"][14], json!(20.0));
    assert_eq!(stats["topTracks"][0]["id"], json!(10));
    assert_eq!(stats["topTracks"][0]["track"], json!(10));
    assert_eq!(stats["topTracks"][0]["count"], json!(5));
    assert_eq!(stats["topArtists"][0]["artist"], json!("Nova Kei"));
    assert_eq!(stats["topAlbums"][0]["album"], json!("Single"));

    let sources = topic("sources", &full).expect("sources");
    assert_eq!(sources["online"], json!(1));
    assert_eq!(sources["problems"], json!(1));
    let list = sources["list"].as_array().expect("sources list");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["name"], json!("Studio"));
    assert_eq!(list[0]["kind"], json!("local"));
    assert_eq!(list[0]["state"], json!("idle"));
    assert_eq!(list[0]["songs"], json!(3240));
    assert_eq!(list[1]["state"], json!("failed"));

    let downloads = topic("downloads", &full).expect("downloads");
    assert_eq!(downloads["count"], json!(2));
    assert_eq!(downloads["active"], json!(1));
    assert_eq!(downloads["progress"], json!(0.75));
    assert_eq!(downloads["used"], json!(4096));

    let sound = topic("sound", &full).expect("sound");
    let volume = sound["volume"].as_f64().expect("volume");
    assert!((volume - 0.65).abs() < 1e-6, "volume {volume}");
    assert_eq!(sound["muted"], json!(false));
    assert_eq!(sound["output"], json!("headphones"));
    assert_eq!(sound["eq"], json!("Flat"));
    assert_eq!(sound["crossfade"], json!(4.0));
    assert_eq!(sound["ambient"][0]["sound"], json!("rain"));
    assert_eq!(sound["sleepLeft"], json!(1790.0));

    let system = topic("system", &full).expect("system");
    assert_eq!(system["time"], json!(NOW_MS));
    assert_eq!(system["date"], json!(NOW_MS));
    assert_eq!(system["greeting"], json!("Good night"));
    assert_eq!(system["battery"], json!(80));
    assert_eq!(system["charging"], json!(false));
    assert_eq!(system["online"], json!(true));

    let theme = topic("theme", &full).expect("theme");
    assert_eq!(theme["background"], json!("#101010"));
    assert_eq!(theme["accent"], json!("#E9B44C"));

    let empty_playing = topic("playing", &empty).expect("empty playing");
    assert_eq!(empty_playing["title"], json!(""));
    assert_eq!(empty_playing["cover"], Value::Null);
    assert_eq!(empty_playing["track"], Value::Null);
    assert_eq!(empty_playing["position"], json!(0.0));
    assert_eq!(empty_playing["format"], json!(""));
    let empty_system = topic("system", &empty).expect("empty system");
    assert_eq!(empty_system["battery"], Value::Null);
    assert_eq!(empty_system["charging"], json!(false));
    assert_eq!(empty_system["online"], json!(true));
    let empty_sound = topic("sound", &empty).expect("empty sound");
    assert_eq!(empty_sound["output"], json!("system"));
    assert_eq!(empty_sound["sleepLeft"], json!(0.0));
    assert!(topic("not-a-topic", &full).is_none());
}

#[test]
fn queue_entries_have_their_own_id() {
    let app = full_app();
    let queue = topic("queue", &app).expect("queue");
    let next = queue["next"].as_array().expect("next");
    assert_eq!(next.len(), 2);
    assert_eq!(next[0]["track"], json!(10));
    assert_eq!(next[1]["track"], json!(10));
    assert_ne!(next[0]["id"], next[1]["id"]);
    assert_ne!(next[0]["key"], next[1]["key"]);
    assert_ne!(queue["currentKey"], next[0]["key"]);
    let first_id = next[0]["id"].as_i64().expect("id");
    let second_id = next[1]["id"].as_i64().expect("id");
    for (id, expected) in [(first_id, 12u32), (second_id, 13u32)] {
        let action = Action {
            name: "queue.jump".to_string(),
            args: json!({"item": id}),
            grants: None,
        };
        let resolved = resolve(&action, &app).expect("jump resolves");
        assert_eq!(
            resolved,
            Resolved::Intent(Intent::Queue(QueueIntent::JumpTo {
                queue: QueueId(5),
                ordinal: expected,
            }))
        );
    }
}

#[test]
fn catalog_has_labels_and_samples() {
    let app = full_app();
    let catalogue = catalog(&app);
    assert!(!catalogue.data.is_empty());
    assert!(!catalogue.actions.is_empty());
    for entry in &catalogue.data {
        assert!(!entry.path.is_empty());
        assert!(!entry.label.is_empty(), "label of {}", entry.path);
        assert_ne!(entry.label, entry.path, "label of {} is readable", entry.path);
        assert!(!entry.sample.is_null(), "sample of {}", entry.path);
        if entry.list {
            assert!(entry.sample.is_array(), "sample of {} is a list", entry.path);
        }
        if let Some((topic_name, field)) = entry.path.split_once('.')
            && topic_name != "theme"
            && topic_name != "size"
            && let Some(value) = topic(topic_name, &app)
        {
            assert_eq!(value.get(field), Some(&entry.sample), "sample of {}", entry.path);
        }
    }
    for action in &catalogue.actions {
        assert!(!action.name.is_empty());
        assert!(!action.label.is_empty(), "label of {}", action.name);
        assert_ne!(action.label, action.name);
        for arg in &action.args {
            assert!(!arg.key.is_empty());
            assert!(!arg.label.is_empty(), "label of {} {}", action.name, arg.key);
        }
    }
}

fn assert_no_private(text: &str) {
    for marker in [
        "secret.internal.example",
        "10.0.0.5",
        "alice",
        "Alice",
        "hunter2",
        "TOKEN",
        "C:\\Users\\",
        "bt:AA:BB",
        "AirPods",
        "Phone",
        "secret/path",
        "secret/component",
    ] {
        assert!(!text.contains(marker), "found private {marker:?} in {text}");
    }
}

#[tokio::test]
async fn nothing_private() {
    let app = full_app();
    for name in [
        "playing",
        "queue",
        "lyrics",
        "library",
        "stats",
        "sources",
        "downloads",
        "sound",
        "system",
        "theme",
    ] {
        let value = topic(name, &app).unwrap_or_else(|| panic!("topic {name}"));
        assert_no_private(&value.to_string());
    }
    let catalogue = catalog(&app);
    for entry in &catalogue.data {
        assert_no_private(&entry.sample.to_string());
    }
    for spec in [
        DataSpec {
            from: DataFrom::Tracks,
            ..DataSpec::default()
        },
        DataSpec {
            from: DataFrom::Albums,
            ..DataSpec::default()
        },
        DataSpec {
            from: DataFrom::Artists,
            ..DataSpec::default()
        },
        DataSpec {
            from: DataFrom::Playlists,
            ..DataSpec::default()
        },
        DataSpec {
            from: DataFrom::Recent,
            ..DataSpec::default()
        },
        DataSpec {
            from: DataFrom::Mixes,
            ..DataSpec::default()
        },
        DataSpec {
            from: DataFrom::Bookmarks,
            ..DataSpec::default()
        },
        DataSpec {
            from: DataFrom::Search,
            text: Some("Light".to_string()),
            ..DataSpec::default()
        },
    ] {
        let items = list(&spec, &app).await.expect("list");
        assert_no_private(&Value::Array(items).to_string());
    }
    let bad = Action {
        name: "playback.volume".to_string(),
        args: json!({"to": "https://secret.internal.example/TOKEN"}),
        grants: None,
    };
    let error = resolve(&bad, &app).expect_err("a string is no volume");
    assert_no_private(&error.to_string());
    let bad = Action {
        name: "web.open".to_string(),
        args: json!({"url": 7}),
        grants: None,
    };
    let error = resolve(&bad, &app).expect_err("a number is no address");
    assert_no_private(&error.to_string());
}

fn action(name: &str, args: Value, grants: Option<Vec<Permission>>) -> Action {
    Action {
        name: name.to_string(),
        args,
        grants,
    }
}

fn playback_intent(intent: PlaybackIntent) -> Resolved {
    Resolved::Intent(Intent::Playback(intent))
}

fn queue_intent(intent: QueueIntent) -> Resolved {
    Resolved::Intent(Intent::Queue(intent))
}

fn library_intent(intent: LibraryIntent) -> Resolved {
    Resolved::Intent(Intent::Library(intent))
}

fn playlist_intent(intent: PlaylistIntent) -> Resolved {
    Resolved::Intent(Intent::Playlist(intent))
}

fn source_intent(intent: SourceIntent) -> Resolved {
    Resolved::Intent(Intent::Source(intent))
}

fn lyrics_intent(intent: LyricsIntent) -> Resolved {
    Resolved::Intent(Intent::Lyrics(intent))
}

fn theme_intent(intent: ThemeIntent) -> Resolved {
    Resolved::Intent(Intent::Theme(intent))
}

fn home_intent(intent: HomeIntent) -> Resolved {
    Resolved::Intent(Intent::Home(intent))
}

fn download_intent(intent: DownloadIntent) -> Resolved {
    Resolved::Intent(Intent::Download(intent))
}

fn screen(request: UiRequest) -> Resolved {
    Resolved::Screen(request)
}

struct Row {
    name: &'static str,
    good_args: Value,
    grants: Option<Vec<Permission>>,
    good: Resolved,
    empty: Option<Resolved>,
    wrong_args: Value,
}

fn row(name: &'static str, good_args: Value, good: Resolved, empty: Option<Resolved>, wrong_args: Value) -> Row {
    Row {
        name,
        good_args,
        grants: None,
        good,
        empty,
        wrong_args,
    }
}

fn action_rows() -> Vec<Row> {
    let bookmark = library_intent(LibraryIntent::AddBookmark {
        track: TrackId(10),
        start_ms: POSITION_MS,
        end_ms: None,
        label: String::new(),
        note: String::new(),
    });
    let mut result = vec![
        row(
            "playback.toggle",
            json!({}),
            playback_intent(PlaybackIntent::Toggle),
            Some(playback_intent(PlaybackIntent::Toggle)),
            json!({"again": true}),
        ),
        row(
            "playback.play",
            json!({}),
            playback_intent(PlaybackIntent::Play),
            Some(playback_intent(PlaybackIntent::Play)),
            json!({"at": 0}),
        ),
        row(
            "playback.pause",
            json!({}),
            playback_intent(PlaybackIntent::Pause),
            Some(playback_intent(PlaybackIntent::Pause)),
            json!({"at": 0}),
        ),
        row(
            "playback.next",
            json!({}),
            playback_intent(PlaybackIntent::Next),
            Some(playback_intent(PlaybackIntent::Next)),
            json!({"skip": 2}),
        ),
        row(
            "playback.previous",
            json!({}),
            playback_intent(PlaybackIntent::Previous),
            Some(playback_intent(PlaybackIntent::Previous)),
            json!({"skip": 2}),
        ),
        row(
            "playback.stop",
            json!({}),
            playback_intent(PlaybackIntent::Stop),
            Some(playback_intent(PlaybackIntent::Stop)),
            json!({"now": true}),
        ),
        row(
            "playback.seek",
            json!({"to": 12.5}),
            playback_intent(PlaybackIntent::SeekTo {
                ms: 12_500,
                play: 7,
                sequence: 0,
            }),
            None,
            json!({"to": "later"}),
        ),
        row(
            "playback.volume",
            json!({"to": 0.5}),
            playback_intent(PlaybackIntent::SetVolume { value: 0.5 }),
            None,
            json!({"to": 2.0}),
        ),
        row(
            "playback.speed",
            json!({"to": 1.5}),
            playback_intent(PlaybackIntent::SetSpeed { value: 1.5 }),
            None,
            json!({"to": 3.0}),
        ),
        row(
            "playback.pitch",
            json!({"to": -3.0}),
            playback_intent(PlaybackIntent::SetPitch { semitones: -3.0 }),
            None,
            json!({"to": 13.0}),
        ),
        row(
            "queue.play",
            json!({"playlist": {"id": 3, "name": "Morning Mix"}}),
            queue_intent(QueueIntent::Play {
                what: PlayTarget::Playlist(PlaylistId(3)),
                start: Start::First,
                shuffle: None,
            }),
            None,
            json!({"liked": false}),
        ),
        row(
            "queue.playNext",
            json!({"album": {"id": 2, "name": "Single"}}),
            queue_intent(QueueIntent::PlayNext {
                what: PlayTarget::Album(AlbumId(2)),
            }),
            None,
            json!({"track": "not-an-id"}),
        ),
        row(
            "queue.add",
            json!({"track": 10}),
            queue_intent(QueueIntent::Append {
                what: PlayTarget::Tracks(vec![TrackId(10)]),
            }),
            None,
            json!({"track": [1, "two"]}),
        ),
        row(
            "queue.jump",
            json!({"item": 13}),
            queue_intent(QueueIntent::JumpTo {
                queue: QueueId(5),
                ordinal: 13,
            }),
            None,
            json!({"item": -1}),
        ),
        row(
            "queue.switch",
            json!({"to": 6}),
            queue_intent(QueueIntent::Switch { queue: QueueId(6) }),
            None,
            json!({"to": "six"}),
        ),
        row(
            "queue.shuffle",
            json!({"to": "albums"}),
            queue_intent(QueueIntent::SetShuffle {
                mode: ShuffleMode::Albums,
            }),
            None,
            json!({"to": "sideways"}),
        ),
        row(
            "queue.repeat",
            json!({"to": "one"}),
            queue_intent(QueueIntent::SetRepeat { mode: RepeatMode::One }),
            None,
            json!({"to": "twice"}),
        ),
        row(
            "track.like",
            json!({"track": 11, "on": false}),
            library_intent(LibraryIntent::SetLiked {
                what: PlayTarget::Tracks(vec![TrackId(11)]),
                on: false,
            }),
            Some(library_intent(LibraryIntent::SetLiked {
                what: PlayTarget::Tracks(vec![TrackId(10)]),
                on: false,
            })),
            json!({"track": 10, "on": "yes"}),
        ),
        row(
            "track.rate",
            json!({"track": 10, "stars": 5}),
            library_intent(LibraryIntent::SetRating {
                what: PlayTarget::Tracks(vec![TrackId(10)]),
                rating: Some(5),
            }),
            None,
            json!({"stars": 9}),
        ),
        row(
            "track.bookmark",
            json!({"track": 10}),
            bookmark.clone(),
            Some(bookmark),
            json!({"track": "nope"}),
        ),
        row(
            "playlist.add",
            json!({"track": 10, "playlist": 3}),
            playlist_intent(PlaylistIntent::Add {
                id: PlaylistId(3),
                what: PlayTarget::Tracks(vec![TrackId(10)]),
            }),
            None,
            json!({"playlist": "Morning Mix"}),
        ),
        row(
            "downloads.add",
            json!({"track": 10}),
            download_intent(DownloadIntent::Add {
                what: PlayTarget::Tracks(vec![TrackId(10)]),
                quality: Quality::Original,
            }),
            None,
            json!({"liked": false}),
        ),
        row(
            "sources.rescan",
            json!({"source": 7}),
            source_intent(SourceIntent::Rescan {
                id: SourceId(7),
                full: false,
            }),
            None,
            json!({"source": "Nowhere"}),
        ),
        row(
            "sound.eq",
            json!({"profile": "Flat"}),
            playback_intent(PlaybackIntent::SetEq {
                curve: Some(EqCurve::flat()),
            }),
            None,
            json!({"profile": "Missing"}),
        ),
        row(
            "sound.output",
            json!({"device": "speakers"}),
            playback_intent(PlaybackIntent::SelectOutput {
                device: Some("speakers".to_string()),
            }),
            None,
            json!({"device": 7}),
        ),
        row(
            "sound.ambient",
            json!({"sound": "rain", "volume": 0.7}),
            playback_intent(PlaybackIntent::SetAmbient {
                layers: vec![AmbientLayer {
                    sound: "rain".to_string(),
                    volume: 0.7,
                }],
            }),
            None,
            json!({"sound": "rain", "volume": 2.0}),
        ),
        row(
            "sound.sleep",
            json!({"minutes": 30}),
            playback_intent(PlaybackIntent::Sleep {
                mode: SleepMode::After { minutes: 30 },
            }),
            None,
            json!({"minutes": -5}),
        ),
        row(
            "sound.crossfade",
            json!({"ms": 3000}),
            playback_intent(PlaybackIntent::SetCrossfade { ms: 3_000 }),
            None,
            json!({"ms": 20_000}),
        ),
        row(
            "lyrics.translate",
            json!({}),
            lyrics_intent(LyricsIntent::Translate),
            Some(lyrics_intent(LyricsIntent::Translate)),
            json!({"on": true}),
        ),
        row(
            "lyrics.layer",
            json!({"layer": "translation", "on": false}),
            lyrics_intent(LyricsIntent::SetLayers {
                layers: LyricLayers {
                    reading: true,
                    romanized: true,
                    translation: false,
                },
            }),
            None,
            json!({"layer": "chorus", "on": true}),
        ),
        row(
            "home.preset",
            json!({"to": 1}),
            home_intent(HomeIntent::Apply { preset: PresetId(1) }),
            None,
            json!({"to": 1.5}),
        ),
        row(
            "home.hideTiles",
            json!({}),
            screen(UiRequest::Command {
                id: "home.hideTiles".to_string(),
                grants: None,
            }),
            Some(screen(UiRequest::Command {
                id: "home.hideTiles".to_string(),
                grants: None,
            })),
            json!({"now": true}),
        ),
        row(
            "theme.mode",
            json!({"to": "light"}),
            theme_intent(ThemeIntent::SetMode { mode: ThemeMode::Light }),
            None,
            json!({"to": "sepia"}),
        ),
        row(
            "app.open",
            json!({"page": "albums", "id": 3, "text": "Night"}),
            screen(UiRequest::Open {
                route: Route {
                    kind: RouteKind::Albums,
                    id: Some(3),
                    text: Some("Night".to_string()),
                },
            }),
            Some(screen(UiRequest::Raise)),
            json!({"page": "teleport"}),
        ),
        Row {
            name: "app.command",
            good_args: json!({"id": "player.next"}),
            grants: Some(vec![Permission::Do {
                area: "library".to_string(),
            }]),
            good: screen(UiRequest::Command {
                id: "player.next".to_string(),
                grants: Some(vec![Permission::Do {
                    area: "library".to_string(),
                }]),
            }),
            empty: None,
            wrong_args: json!({"id": 5}),
        },
        row(
            "web.open",
            json!({"url": "https://example.com/a"}),
            screen(UiRequest::Browse {
                url: Private::new("https://example.com/a"),
                ask: true,
            }),
            None,
            json!({"url": 7}),
        ),
    ];
    result.sort_by_key(|row| row.name);
    result
}

#[test]
fn zero_volume_removes_only_the_selected_ambient_sound() {
    let app = full_app();
    let stop = |sound: &str| {
        resolve(
            &action("sound.ambient", json!({"sound": sound, "volume": 0}), None),
            &app,
        )
    };
    assert_eq!(
        stop("rain"),
        Ok(playback_intent(PlaybackIntent::SetAmbient { layers: vec![] }))
    );
    assert_eq!(
        stop("wind"),
        Ok(playback_intent(PlaybackIntent::SetAmbient {
            layers: vec![AmbientLayer {
                sound: "rain".to_string(),
                volume: 0.4,
            }],
        }))
    );
}

#[test]
fn bookmark_seconds_apply_only_to_one_song() {
    let app = full_app();
    assert_eq!(
        resolve(&action("queue.play", json!({"track": 10, "at": 47.025}), None), &app),
        Ok(queue_intent(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(10)]),
            start: Start::Bookmark { ms: 47_025 },
            shuffle: None,
        }))
    );
    for args in [
        json!({"track": 10, "at": -1}),
        json!({"track": 10, "at": 5, "start": 1}),
        json!({"track": [1, 2], "at": 5}),
        json!({"album": 1, "at": 5}),
    ] {
        assert_eq!(
            resolve(&action("queue.play", args, None), &app),
            Err(ActionError::InvalidArgument("at"))
        );
    }
}

#[test]
fn every_action_becomes_the_right_intent() {
    let app = full_app();
    let rows = action_rows();
    let catalogue = catalog(&app);
    let mut table_names: Vec<&str> = rows.iter().map(|row| row.name).collect();
    table_names.sort_unstable();
    let mut catalogue_names: Vec<&str> = catalogue.actions.iter().map(|action| action.name.as_str()).collect();
    catalogue_names.sort_unstable();
    assert_eq!(table_names, catalogue_names);

    for row in &rows {
        let entry = catalogue
            .actions
            .iter()
            .find(|entry| entry.name.as_str() == row.name)
            .expect("catalogue action");
        let good = action(row.name, row.good_args.clone(), row.grants.clone());
        assert_eq!(needs(&good), entry.needs, "needs of {}", row.name);
        assert_eq!(
            resolve(&good, &app),
            Ok(row.good.clone()),
            "good arguments of {}",
            row.name
        );
        let empty = resolve(&action(row.name, json!({}), row.grants.clone()), &app);
        match &row.empty {
            Some(expected) => assert_eq!(empty, Ok(expected.clone()), "empty arguments of {}", row.name),
            None => assert!(empty.is_err(), "missing arguments of {} are refused", row.name),
        }
        let wrong = resolve(&action(row.name, row.wrong_args.clone(), row.grants.clone()), &app);
        assert!(wrong.is_err(), "wrong arguments of {} are refused: {wrong:?}", row.name);
        let unknown = resolve(&action(row.name, json!({"notAnArgument": 1}), row.grants.clone()), &app);
        assert_eq!(
            unknown,
            Err(ActionError::UnknownArgument),
            "unknown argument of {}",
            row.name
        );
    }

    assert_eq!(
        resolve(&action("playback.seek", json!({"by": -5}), None), &app),
        Ok(playback_intent(PlaybackIntent::SeekBy { delta_ms: -5_000 }))
    );
    match resolve(&action("playback.volume", json!({"by": 0.2}), None), &app) {
        Ok(Resolved::Intent(Intent::Playback(PlaybackIntent::SetVolume { value }))) => {
            assert!((value - 0.85).abs() < 1e-6, "volume {value}");
        }
        other => panic!("volume by: {other:?}"),
    }
    match resolve(&action("playback.speed", json!({"by": -0.25}), None), &app) {
        Ok(Resolved::Intent(Intent::Playback(PlaybackIntent::SetSpeed { value }))) => {
            assert!((value - 1.0).abs() < 1e-6, "speed {value}");
        }
        other => panic!("speed by: {other:?}"),
    }
    assert_eq!(
        resolve(&action("playback.pitch", json!({"by": 2.0}), None), &app),
        Ok(playback_intent(PlaybackIntent::SetPitch { semitones: 2.0 }))
    );
    assert_eq!(
        resolve(&action("queue.play", json!({"mix": "mostPlayed"}), None), &app),
        Ok(queue_intent(QueueIntent::Play {
            what: PlayTarget::Mix(MixKind::MostPlayed),
            start: Start::First,
            shuffle: None,
        }))
    );
    assert_eq!(
        resolve(&action("queue.play", json!({"liked": true}), None), &app),
        Ok(queue_intent(QueueIntent::Play {
            what: PlayTarget::Liked,
            start: Start::First,
            shuffle: None,
        }))
    );
    assert_eq!(
        resolve(
            &action("queue.play", json!({"track": 10, "start": 2, "shuffle": true}), None),
            &app
        ),
        Ok(queue_intent(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(10)]),
            start: Start::Place { index: 2 },
            shuffle: Some(ShuffleMode::Tracks),
        }))
    );
    let spec = DataSpec {
        from: DataFrom::Tracks,
        album: Some(IdRef::Number(2)),
        sort: Some(DataSort::Added),
        ..DataSpec::default()
    };
    let list_value = serde_json::to_value(&spec).expect("spec serializes");
    assert_eq!(
        resolve(&action("queue.play", json!({"list": list_value}), None), &app),
        Ok(queue_intent(QueueIntent::Play {
            what: PlayTarget::List {
                filter: TrackFilter::Album(AlbumId(2)),
                sort: TrackSort {
                    by: TrackSortKey::Added,
                    descending: true,
                },
            },
            start: Start::First,
            shuffle: None,
        }))
    );
    assert_eq!(
        resolve(&action("queue.play", json!({"list": "songs"}), None), &app),
        Err(ActionError::UnresolvedList)
    );
    assert_eq!(
        resolve(&action("track.rate", json!({"track": 11, "stars": 0}), None), &app),
        Ok(library_intent(LibraryIntent::SetRating {
            what: PlayTarget::Tracks(vec![TrackId(11)]),
            rating: None,
        }))
    );
    assert_eq!(
        resolve(&action("sound.sleep", json!({"minutes": 0}), None), &app),
        Ok(playback_intent(PlaybackIntent::Sleep { mode: SleepMode::Off }))
    );
    assert_eq!(
        resolve(&action("home.preset", json!({"to": "next"}), None), &app),
        Ok(home_intent(HomeIntent::Apply { preset: PresetId(1) }))
    );
    assert_eq!(
        resolve(&action("home.preset", json!({"to": "Dawn"}), None), &app),
        Ok(home_intent(HomeIntent::Apply { preset: PresetId(1) }))
    );
    assert_eq!(
        resolve(&action("theme.mode", json!({"to": "next"}), None), &app),
        Ok(theme_intent(ThemeIntent::SetMode {
            mode: ThemeMode::Amoled,
        }))
    );
    assert_eq!(
        resolve(&action("track.bookmark", json!({"track": 11}), None), &app),
        Ok(library_intent(LibraryIntent::AddBookmark {
            track: TrackId(11),
            start_ms: 0,
            end_ms: None,
            label: String::new(),
            note: String::new(),
        }))
    );
}

#[test]
fn every_playback_queue_and_sound_intent_is_reachable() {
    let app = full_app();
    let mut reached = BTreeSet::new();
    for row in action_rows() {
        let request = action(row.name, row.good_args.clone(), row.grants.clone());
        if let Ok(Resolved::Intent(intent)) = resolve(&request, &app) {
            let value = serde_json::to_value(&intent).expect("intent serializes");
            let group = value["kind"].as_str().expect("intent group");
            let variant = value["value"]["kind"].as_str().expect("intent kind");
            if matches!(group, "playback" | "queue" | "sound") {
                reached.insert(format!("{group}.{variant}"));
            }
        }
    }
    let seek_by = action("playback.seek", json!({"by": -5}), None);
    if let Ok(Resolved::Intent(intent)) = resolve(&seek_by, &app) {
        let value = serde_json::to_value(&intent).expect("intent serializes");
        if value["kind"].as_str() == Some("playback") {
            reached.insert(format!("playback.{}", value["value"]["kind"].as_str().expect("kind")));
        }
    }

    let known: &[(&str, Option<&str>)] = &[
        ("playback.toggle", None),
        ("playback.play", None),
        ("playback.pause", None),
        ("playback.stop", None),
        ("playback.next", None),
        ("playback.previous", None),
        ("playback.seekTo", None),
        ("playback.seekBy", None),
        ("playback.setVolume", None),
        ("playback.setMuted", Some("mute is a direct bind of the toggle block")),
        ("playback.setSpeed", None),
        ("playback.setPitch", None),
        ("playback.setLoop", Some("A-B loops are set on the player page")),
        ("playback.setEq", None),
        ("playback.setGainMode", Some("gain mode belongs to the sound page")),
        ("playback.setCrossfade", None),
        ("playback.setBalance", Some("balance belongs to the sound page")),
        ("playback.setMono", Some("mono belongs to the sound page")),
        (
            "playback.setFadeOnPause",
            Some("fade on pause belongs to the sound page"),
        ),
        (
            "playback.setCrossfadeOnSkip",
            Some("crossfade on skip belongs to the sound page"),
        ),
        (
            "playback.setSkipSilence",
            Some("skip silence belongs to the sound page"),
        ),
        ("playback.setAmbient", None),
        ("playback.sleep", None),
        (
            "playback.stopAfterCurrent",
            Some("stop after this song belongs to the practice controls"),
        ),
        ("playback.selectVersion", Some("versions are chosen on the player page")),
        ("playback.selectOutput", None),
        ("queue.play", None),
        ("queue.playNext", None),
        ("queue.append", None),
        ("queue.remove", Some("queue edits belong to the queue page")),
        ("queue.move", Some("queue edits belong to the queue page")),
        ("queue.jumpTo", None),
        ("queue.clear", Some("queue edits belong to the queue page")),
        ("queue.setShuffle", None),
        ("queue.setRepeat", None),
        ("queue.switch", None),
        ("queue.create", Some("creating a queue belongs to the queue page")),
        ("queue.rename", Some("renaming a queue belongs to the queue page")),
        ("queue.delete", Some("deleting a queue belongs to the queue page")),
        ("sound.saveEq", Some("equaliser profiles are managed on the sound page")),
        (
            "sound.deleteEq",
            Some("equaliser profiles are managed on the sound page"),
        ),
        (
            "sound.importEq",
            Some("equaliser profiles are managed on the sound page"),
        ),
        (
            "sound.useHeadphones",
            Some("headphone curves are managed on the sound page"),
        ),
        (
            "sound.saveDevice",
            Some("device profiles are managed on the sound page"),
        ),
        (
            "sound.forgetDevice",
            Some("device profiles are managed on the sound page"),
        ),
    ];
    let mut all_known = BTreeSet::new();
    for (key, left_out) in known {
        all_known.insert((*key).to_string());
        if let Some(reason) = left_out {
            assert!(!reason.is_empty(), "{key} says why it is left out");
            assert!(
                !reached.contains(*key),
                "{key} is listed as left out, so no action reaches it"
            );
        } else {
            assert!(reached.contains(*key), "{key} has an action");
        }
    }
    for key in &reached {
        assert!(all_known.contains(key), "{key} is a known intent variant");
    }
}

async fn run_list(app: &TestApp, spec: DataSpec) -> (Vec<Value>, Query) {
    let before = app.asks.lock().expect("asks lock").len();
    let items = list(&spec, app).await.expect("the list answers");
    let asks = app.asks.lock().expect("asks lock");
    assert_eq!(asks.len(), before + 1, "a list asks the library once");
    (items, asks.last().expect("one query").clone())
}

fn assert_item_shape(items: &[Value]) {
    for item in items {
        let object = item.as_object().expect("an item is an object");
        for key in object.keys() {
            assert!(
                ITEM_FIELDS.contains(&key.as_str()),
                "item key {key} is part of a list item"
            );
        }
        assert!(object.contains_key("id"), "an item has an id");
        assert!(
            object.contains_key("title") || object.contains_key("name"),
            "an item has a title or a name"
        );
    }
}

fn ids(items: &[Value]) -> Vec<i64> {
    items
        .iter()
        .map(|item| item["id"].as_i64().expect("a numeric id"))
        .collect()
}

#[tokio::test]
async fn new_lobby_lists_use_heart_time_and_release_year() {
    let app = full_app();
    for (id, key) in [("recent-likes", "track"), ("new-releases", "album")] {
        let widget = au_widgets::builtin::find(id).unwrap();
        widget.manifest().unwrap();
        let json: Value = serde_json::from_slice(widget.file("widget.json").unwrap()).unwrap();
        let spec: DataSpec = serde_json::from_value(json["data"]["last"].clone()).unwrap();
        let (items, query) = run_list(&app, spec).await;
        assert!(!items.is_empty());
        if key == "track" {
            assert!(matches!(
                query,
                Query::Recent {
                    what: au_contracts::engine::RecentKind::Liked,
                    ..
                }
            ));
        } else {
            assert!(
                matches!(query, Query::Albums {sort, ..} if sort.descending && sort.by == au_contracts::engine::AlbumSortKey::Year)
            );
        }
        let cover = &json["views"][0]["view"]["children"][0]["children"][1]["children"][0]["show"];
        assert_eq!(cover["press"]["args"][key], "{item.id}");
    }
}

#[tokio::test]
async fn every_list_field_works() {
    let app = full_app();
    for from in DataFrom::ALL {
        let spec = match from {
            DataFrom::Search => DataSpec {
                from: *from,
                text: Some("Light".to_string()),
                ..DataSpec::default()
            },
            _ => DataSpec {
                from: *from,
                ..DataSpec::default()
            },
        };
        let (items, query) = run_list(&app, spec).await;
        assert!(!items.is_empty(), "{from:?} gives items");
        assert_item_shape(&items);
        let asked = match from {
            DataFrom::Tracks => matches!(query, Query::Tracks { .. }),
            DataFrom::Albums => matches!(query, Query::Albums { .. }),
            DataFrom::Artists => matches!(query, Query::Artists { .. }),
            DataFrom::Playlists => matches!(query, Query::Playlists),
            DataFrom::Recent => matches!(query, Query::Recent { limit: 50, .. }),
            DataFrom::Mixes => matches!(query, Query::Mixes),
            DataFrom::Bookmarks => matches!(query, Query::Bookmarks { track: None }),
            DataFrom::Search => matches!(query, Query::Search { ref text, limit: 50 } if text.as_str() == "Light"),
        };
        assert!(asked, "{from:?} asked the right query: {query:?}");
    }

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            playlist: Some(IdRef::Number(3)),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10, 12]);
    assert!(
        matches!(query, Query::PlaylistItems { id, offset: 0, limit: 50 } if id == PlaylistId(3)),
        "{query:?}"
    );

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            album: Some(IdRef::Named { id: 2 }),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10, 12]);
    assert!(
        matches!(query, Query::Tracks { ref filter, .. } if filter == &TrackFilter::Album(AlbumId(2))),
        "{query:?}"
    );

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            artist: Some(IdRef::Number(1)),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10, 12]);
    assert!(
        matches!(query, Query::Tracks { ref filter, .. } if filter == &TrackFilter::Artist(ArtistId(1))),
        "{query:?}"
    );

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            genre: Some("Jazz".to_string()),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10, 12]);
    assert!(
        matches!(query, Query::Tracks { ref filter, .. } if filter == &TrackFilter::Genre("Jazz".to_string())),
        "{query:?}"
    );

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            source: Some(IdRef::Number(7)),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10, 11, 13]);
    assert!(
        matches!(query, Query::Tracks { ref filter, .. } if filter == &TrackFilter::Source(SourceId(7))),
        "{query:?}"
    );

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            source: Some(IdRef::Text("Studio".to_string())),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10, 11, 13]);
    assert!(
        matches!(query, Query::Tracks { ref filter, .. } if filter == &TrackFilter::Source(SourceId(7))),
        "{query:?}"
    );

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            liked: Some(true),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10, 12]);
    assert!(
        matches!(query, Query::Tracks { ref filter, .. } if filter == &TrackFilter::Liked),
        "{query:?}"
    );

    let rules = SmartRules {
        match_all: true,
        rules: Vec::new(),
        sort: TrackSort::default(),
        limit: None,
    };
    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            rules: Some(rules.clone()),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(items.len(), 4);
    assert!(
        matches!(query, Query::Tracks { ref filter, .. } if filter == &TrackFilter::Rules(rules)),
        "{query:?}"
    );

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Search,
            text: Some("Light".to_string()),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10]);
    assert!(
        matches!(query, Query::Search { ref text, limit: 50 } if text.as_str() == "Light"),
        "{query:?}"
    );

    for sort in DataSort::ALL {
        let spec = DataSpec {
            from: DataFrom::Tracks,
            sort: Some(*sort),
            ..DataSpec::default()
        };
        let (items, query) = run_list(&app, spec.clone()).await;
        let got = ids(&items);
        match sort {
            DataSort::Title => assert_eq!(got, vec![11, 12, 13, 10]),
            DataSort::Artist => assert_eq!(got, vec![10, 12, 13, 11]),
            DataSort::Album => assert_eq!(got, vec![13, 11, 10, 12]),
            DataSort::Added => assert_eq!(got, vec![10, 11, 12, 13]),
            DataSort::LastPlayed => assert_eq!(got, vec![10, 11, 12, 13]),
            DataSort::PlayCount => assert_eq!(got, vec![12, 10, 11, 13]),
            DataSort::Duration => assert_eq!(got, vec![10, 12, 11, 13]),
            DataSort::Rating => assert_eq!(got, vec![13, 10, 11, 12]),
            DataSort::Year => assert_eq!(got, vec![10, 11, 12, 13]),
            DataSort::Random => {
                assert_eq!(
                    got.iter().copied().collect::<BTreeSet<_>>(),
                    BTreeSet::from([10, 11, 12, 13])
                );
                let (again, _) = run_list(&app, spec).await;
                assert_eq!(ids(&again), got, "random order is the same all day");
            }
        }
        assert!(matches!(query, Query::Tracks { limit: 500, .. }), "{sort:?}: {query:?}");
    }

    let daily = DataSpec {
        from: DataFrom::Tracks,
        pick: Some(DataPick::Daily),
        ..DataSpec::default()
    };
    let (items, query) = run_list(&app, daily).await;
    assert_eq!(items.len(), 1);
    assert_item_shape(&items);
    assert!(matches!(query, Query::Tracks { limit: 500, .. }), "{query:?}");

    let (items, query) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            limit: Some(2),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![10, 11]);
    assert!(matches!(query, Query::Tracks { limit: 2, .. }), "{query:?}");

    let (items, _) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            limit: Some(99),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(items.len(), 4);
    assert!(items.len() <= usize::try_from(MAX_LIST_LIMIT).expect("limit fits"));

    let (items, _) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            sort: Some(DataSort::Title),
            limit: Some(2),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![11, 12]);

    let (items, _) = run_list(
        &app,
        DataSpec {
            from: DataFrom::Tracks,
            sort: Some(DataSort::Title),
            ..DataSpec::default()
        },
    )
    .await;
    assert_eq!(ids(&items), vec![11, 12, 13, 10]);
}

#[tokio::test]
async fn daily_pick_stays_the_same_for_a_day() {
    let mut app = full_app();
    let spec = DataSpec {
        from: DataFrom::Tracks,
        pick: Some(DataPick::Daily),
        ..DataSpec::default()
    };
    app.now_ms = NOW_MS;
    app.offset_min = 120;
    let first = run_list(&app, spec.clone()).await.0;
    assert_eq!(first.len(), 1);
    let picked = first[0]["id"].as_i64().expect("id");
    app.now_ms = 1_798_287_300_000;
    let second = run_list(&app, spec.clone()).await.0;
    assert_eq!(second[0]["id"].as_i64(), Some(picked), "same local day, same pick");
    app.now_ms = 1_798_322_399_000;
    let third = run_list(&app, spec.clone()).await.0;
    assert_eq!(third[0]["id"].as_i64(), Some(picked), "just before the local midnight");

    let mut picks = BTreeSet::from([picked]);
    for day in 1..=10 {
        app.now_ms = 1_798_241_400_000 + i64::from(day) * 86_400_000;
        let items = run_list(&app, spec.clone()).await.0;
        picks.insert(items[0]["id"].as_i64().expect("id"));
    }
    assert!(picks.len() > 1, "another local day picks again: {picks:?}");
}
