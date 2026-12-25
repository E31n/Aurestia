//! Fixed app data shared by the built-in tile tests.
#![cfg(test)]

use std::path::Path;
use std::sync::Arc;

use au_contracts::engine::{
    ArtistPage, Bookmark, DayTotal, DownloadItem, DownloadState, DownloadsSlice, EngineApi as _, ItemOrigin,
    LibrarySlice, MixCard, MixKind, PlayStatus, PlaybackSlice, Query, QueryResult, QueueItem, QueueSlice, QueueSummary,
    Ranked, RecentItem, Slices, SourceState, SourceStatus, SourcesSlice, StatsReport, SystemSlice, TrackPage,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{ArtRef, ArtState, Size};
use au_contracts::ids::{AlbumId, ArtistId, BookmarkId, CoverId, PlaylistId, QueueId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    AlbumRef, Artist, ArtistRef, AudioFormat, Codec, Playlist, PlaylistKind, SyncState, Track, TrackState, Trim,
};
use au_contracts::platform::{Battery, Dirs, Network};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::rt::BoxFut;
use au_contracts::widget::{Block, Node, WidgetFrame, WidgetOrigin};
use au_testkit::{FakeEngine, FakeFiles, FakeRuntime};
use au_widgets::builtin;
use au_widgets::catalog::AppData;
use au_widgets::host::{Storage, WidgetHost};
use serde_json::{Value, json};

const NOW: i64 = 1_798_241_400_000;
pub const STATES: [&str; 5] = ["normal", "idle", "empty", "offline", "long"];

const SONGS: [(&str, u32); 14] = [
    ("Copper rain", 226),
    ("Gull atlas", 310),
    ("Tin orchard", 146),
    ("Glass courier", 282),
    ("Orbit in wool", 110),
    ("Blush engine", 197),
    ("Salt window", 370),
    ("Foam stairs", 155),
    ("Apricot night", 260),
    ("Wax river", 182),
    ("Lilac transit", 338),
    ("Nine moths", 120),
    ("Silk buoy", 217),
    ("Linen signal", 305),
];

fn songs(long: bool) -> Vec<Track> {
    let artists = [
        "Iris Vale",
        "Kite bureau",
        "Rin Umbra",
        "Aster Hatch",
        "Indigo ferry",
        "Nami Venn",
        "Cove Lune",
    ];
    SONGS
        .iter()
        .enumerate()
        .map(|(i, &(title, seconds))| {
            let id = i as i64 + 1;
            let artist = i % artists.len();
            Track {
                id: TrackId(id),
                title: if long {
                    format!(
                        "أضواء بعيدة فوق المدينة الصامتة عند آخر محطة قبل الفجر {title} {}",
                        "Echoes of rain ".repeat(6)
                    )
                } else {
                    title.into()
                },
                artists: vec![ArtistRef {
                    id: ArtistId(artist as i64 + 1),
                    name: if long {
                        "فرقة المدينة البعيدة ".repeat(5)
                    } else {
                        artists[artist].into()
                    },
                }],
                album: Some(AlbumRef {
                    id: AlbumId(id),
                    title: format!("Paper seas {id}"),
                }),
                disc_no: None,
                track_no: None,
                year: None,
                genres: Vec::new(),
                duration_ms: seconds * 1000,
                cover: Some(CoverId(id)),
                versions: Vec::new(),
                state: TrackState {
                    liked: i.is_multiple_of(2),
                    rating: None,
                    play_count: (i * 5 % 14) as u32,
                    skip_count: 0,
                    last_played_at: Some(NOW - (15 - id) * 600_000),
                    added_at: NOW - id * 86_400_000,
                },
                trim: Trim::default(),
                bpm: None,
                key: None,
            }
        })
        .collect()
}

struct Source {
    engine: Arc<FakeEngine>,
    songs: Vec<Track>,
}

fn entry(track: &Track) -> QueueItem {
    QueueItem {
        ordinal: 100 + track.id.0 as u32,
        track: track.id,
        title: track.title.clone(),
        artist: track.artists[0].name.clone(),
        cover: track.cover,
        duration_ms: track.duration_ms,
        origin: ItemOrigin::Context,
    }
}

fn socket(id: i64, name: &str, state: SourceState, tracks: u32) -> SourceStatus {
    SourceStatus {
        config: SourceConfig {
            id: SourceId(id),
            kind: if id == 1 {
                SourceKind::Local
            } else {
                SourceKind::Subsonic
            },
            name: name.into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: json!({}),
        },
        state,
        tracks,
        last_sync_at: None,
        capabilities: Capabilities::default(),
    }
}

impl Source {
    fn new(state: &str) -> Self {
        assert!(STATES.contains(&state));
        let engine = FakeEngine::new();
        let offline = state == "offline";
        engine.set_system(SystemSlice {
            network: if offline { Network::Offline } else { Network::Unmetered },
            battery: Some(Battery {
                percent: 73,
                charging: false,
            }),
            ..SystemSlice::default()
        });
        if state == "empty" {
            return Self {
                engine,
                songs: Vec::new(),
            };
        }
        let songs = songs(state == "long");
        if state != "idle" {
            engine.set_playback(PlaybackSlice {
                status: PlayStatus::Playing,
                track: Some(songs[0].clone()),
                format: Some(AudioFormat {
                    codec: Codec::Flac,
                    sample_rate_hz: Some(44_100),
                    bit_depth: Some(16),
                    channels: Some(2),
                    bitrate_kbps: None,
                }),
                position_ms: 82_000,
                duration_ms: songs[0].duration_ms,
                ..PlaybackSlice::default()
            });
        }
        engine.set_library(LibrarySlice {
            tracks: 14,
            albums: 14,
            artists: 7,
            total_ms: duration(&songs),
            analysed: 14,
            revision: 1,
        });
        engine.set_queue(QueueSlice {
            active: QueueId(1),
            queues: ["Morning", "Studio", "Night"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| QueueSummary {
                    id: QueueId(i as i64 + 1),
                    name: name.into(),
                    icon: "playlist".into(),
                    count: 8,
                    current_title: Some(songs[i].title.clone()),
                    position_ms: 0,
                    speed: 1.,
                })
                .collect(),
            count: 8,
            current: Some(entry(&songs[0])),
            place: Some(0),
            next: songs[1..8].iter().map(entry).collect(),
            after_current_ms: duration(&songs[1..8]),
            ..QueueSlice::default()
        });
        let remote = match state {
            "offline" => SourceState::Offline,
            "idle" => SourceState::NeedsLogin,
            "long" => SourceState::Syncing {
                done: 2,
                total: Some(5),
            },
            _ => SourceState::Idle,
        };
        engine.set_sources(SourcesSlice {
            sources: vec![
                socket(1, "On device", SourceState::Idle, 9),
                socket(2, "Moon pier", remote, 5),
            ],
            ..Default::default()
        });
        engine.set_downloads(DownloadsSlice {
            items: songs[..6]
                .iter()
                .enumerate()
                .map(|(i, track)| {
                    let active = i > 3 && !offline && state != "idle";
                    DownloadItem {
                        track: track.id,
                        version: VersionId(track.id.0),
                        title: track.title.clone(),
                        state: if active {
                            DownloadState::Running
                        } else {
                            DownloadState::Done
                        },
                        bytes_done: if active { 240 } else { 1000 },
                        bytes_total: Some(1000),
                        error: None,
                    }
                })
                .collect(),
            ..DownloadsSlice::default()
        });
        Self { engine, songs }
    }
}

fn duration(songs: &[Track]) -> u64 {
    songs.iter().map(|t| u64::from(t.duration_ms)).sum()
}

impl AppData for Source {
    fn slices(&self) -> &Slices {
        self.engine.slices()
    }

    fn unix_ms(&self) -> i64 {
        NOW
    }

    fn mono_ms(&self) -> u64 {
        self.engine.mono_ms()
    }

    fn art(&self, _: &ArtRef) -> ArtState {
        ArtState::Loading {
            fallback: "sample".into(),
        }
    }

    fn stats(&self) -> StatsReport {
        if self.songs.is_empty() {
            return StatsReport::default();
        }
        let by_day: Vec<_> = (1..=25)
            .map(|day| DayTotal {
                day: 20_261_200 + day,
                listened_ms: (day as u64 * 13 % 47 + 9) * 60_000,
            })
            .collect();
        StatsReport {
            plays: 250,
            listened_ms: by_day.iter().map(|d| d.listened_ms).sum(),
            streak_days: 25,
            by_day,
            by_hour: (0..24).map(|h| (h * 17 % 31) * 60_000).collect(),
            top_tracks: self
                .songs
                .iter()
                .take(6)
                .zip([31, 24, 17, 9, 4, 1])
                .map(|(song, plays)| Ranked {
                    id: song.id.0,
                    name: song.title.clone(),
                    plays,
                    listened_ms: u64::from(plays * song.duration_ms),
                    cover: song.cover,
                })
                .collect(),
            ..StatsReport::default()
        }
    }

    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        let songs = &self.songs;
        let page = |items: &[Track]| {
            QueryResult::Tracks(TrackPage {
                items: items.to_vec(),
                total: items.len() as u32,
                offset: 0,
            })
        };
        let answer = match query {
            Query::Tracks { .. } => page(songs),
            Query::PlaylistItems { id, .. } => page(match id.0 {
                1 if !songs.is_empty() => &songs[..8],
                2 if !songs.is_empty() => &songs[8..],
                _ => &[],
            }),
            Query::Playlists => QueryResult::Playlists(
                songs
                    .chunks(8)
                    .enumerate()
                    .map(|(i, tracks)| Playlist {
                        id: PlaylistId(i as i64 + 1),
                        name: ["Roof garden", "Tram lights"][i].into(),
                        kind: PlaylistKind::Manual,
                        track_count: tracks.len() as u32,
                        duration_ms: duration(tracks),
                        cover: tracks[0].cover,
                        source: None,
                        sync: SyncState::LocalOnly,
                        updated_at: NOW - i as i64 * 1000,
                        rules: None,
                    })
                    .collect(),
            ),
            Query::Artists { .. } => {
                let mut items: Vec<Artist> = Vec::new();
                for song in songs {
                    let who = &song.artists[0];
                    match items.iter_mut().find(|artist| artist.id == who.id) {
                        Some(artist) => artist.track_count += 1,
                        None => items.push(Artist {
                            id: who.id,
                            name: who.name.clone(),
                            album_count: 1,
                            track_count: 1,
                            cover: song.cover,
                        }),
                    }
                }
                QueryResult::Artists(ArtistPage {
                    total: items.len() as u32,
                    items,
                    offset: 0,
                })
            }
            Query::Mixes => QueryResult::Mixes(
                [MixKind::MostPlayed, MixKind::RecentlyAdded, MixKind::OnThisDay]
                    .into_iter()
                    .zip(songs.chunks(4))
                    .map(|(kind, group)| MixCard {
                        kind,
                        because: None,
                        covers: group.iter().filter_map(|t| t.cover).collect(),
                        count: 4,
                    })
                    .collect(),
            ),
            Query::Recent { .. } => QueryResult::Recent(
                songs
                    .iter()
                    .rev()
                    .take(4)
                    .map(|t| RecentItem {
                        at: t.state.last_played_at.expect("last play"),
                        album: None,
                        track: Some(t.clone()),
                    })
                    .collect(),
            ),
            Query::Bookmarks { .. } => QueryResult::Bookmarks(
                songs
                    .iter()
                    .take(1)
                    .map(|t| Bookmark {
                        id: BookmarkId(1),
                        track: t.id,
                        start_ms: 47_000,
                        end_ms: None,
                        label: "Brass entrance".into(),
                        note: String::new(),
                        created_at: NOW - 60_000,
                    })
                    .collect(),
            ),
            _ => {
                return Box::pin(std::future::ready(Err(CoreError::new(
                    ErrorCode::Unsupported,
                    "no fixture",
                ))));
            }
        };
        Box::pin(std::future::ready(Ok(answer)))
    }
}

pub fn manifest(id: &str) -> Value {
    let file = builtin::find(id).unwrap_or_else(|| panic!("missing widget {id}"));
    serde_json::from_slice(file.file("widget.json").expect("manifest")).expect("JSON")
}

pub fn frame(id: &str, [w, h]: [f32; 2], state: &str, config: Value) -> WidgetFrame {
    let app = Arc::new(Source::new(state));
    let dirs = Dirs {
        data: "/data".into(),
        cache: "/cache".into(),
        logs: "/logs".into(),
    };
    let mut host = WidgetHost::new(app.clone(), None, Storage::new(FakeFiles::new(), dirs));
    host.register(&manifest(id), WidgetOrigin::Builtin, &[], None)
        .expect("register");
    host.mount("sample", id, Size { w, h }, config).expect("mount");
    let rt = FakeRuntime::new();
    while let Some(actions) = rt.block_on(host.step()) {
        assert!(actions.is_empty());
    }
    // List results are coalesced. Draw again after the host's rate limit.
    app.engine.set_mono_ms(100);
    host.run_due();
    let widgets = host.widgets().borrow().clone();
    assert!(
        widgets.problems.is_empty(),
        "{id} {state} {w}x{h}: {:?}",
        widgets.problems
    );
    let frame = host.frame("sample").borrow().clone();
    assert!(frame.revision > 0, "{id} did not publish");
    check_presses(&mut host, &frame.root);
    frame.as_ref().clone()
}

// Resolve actions through the same grants and named lists as an actual tap.
// The fake app receives no intents, so each press sees exactly the captured data.
fn check_presses(host: &mut WidgetHost, node: &Node) {
    if let Some(press) = &node.common.press {
        assert!(node.common.label.as_deref().is_some_and(|s| !s.is_empty()), "{press}");
        assert_eq!(
            host.press("sample", press).len(),
            1,
            "{press}: {:?}",
            host.widgets().borrow().problems
        );
    }
    match &node.block {
        Block::Row { children, .. }
        | Block::Column { children, .. }
        | Block::Stack { children }
        | Block::Grid { children, .. }
        | Block::Scroll { children }
        | Block::Carousel { children, .. }
        | Block::Ring { children, .. } => {
            for child in children {
                check_presses(host, child);
            }
        }
        _ => {}
    }
}

pub fn golden(id: &str, size: [f32; 2], state: &str) {
    snapshot(id, size, state, &frame(id, size, state, json!({})));
}

pub fn snapshot(id: &str, [w, h]: [f32; 2], state: &str, actual: &WidgetFrame) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(id)
        .join(format!("{state}-{w}x{h}.json"));
    if std::env::var("UPDATE_GOLDEN").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().expect("widget folder")).expect("golden folder");
        std::fs::write(
            &path,
            format!("{}\n", serde_json::to_string_pretty(actual).expect("frame")),
        )
        .expect("golden");
        return;
    }
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let expected: WidgetFrame = serde_json::from_slice(&bytes).expect("golden frame");
    compare(&json!(expected), &json!(actual), &path.display().to_string());
}

fn compare(expected: &Value, actual: &Value, path: &str) {
    match (expected, actual) {
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{path} block count");
            for (i, (left, right)) in a.iter().zip(b).enumerate() {
                compare(left, right, &format!("{path}[{i}]"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            assert_eq!(
                a.keys().collect::<Vec<_>>(),
                b.keys().collect::<Vec<_>>(),
                "{path} fields"
            );
            for (key, value) in a {
                compare(value, &b[key], &format!("{path}.{key}"));
            }
        }
        _ => assert_eq!(expected, actual, "{path}"),
    }
}
