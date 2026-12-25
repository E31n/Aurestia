//! Decoding, measurement and resumable library analysis.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_analysis::features::{Features, distance, features};
use au_analysis::jobs::{ALGO_VERSION, Analyzer, Budget, Input, measure_one};
use au_analysis::loudness::loudness;
use au_audio::decode::ByteSource;
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::library::KeyedTrack;
use au_contracts::model::{AudioFormat, Codec};
use au_contracts::platform::{Battery, Platform};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{MediaRepo, TrackAnalysis};
use au_store::sources::SourceRepo;
use au_store::state::{PlayRecord, StateRepo};
use au_testkit::audio_files::{fixture, sine, wav};
use au_testkit::{FakePlatform, FakeRuntime, START, library};
use tokio::sync::watch;

struct Bytes {
    data: Cursor<Vec<u8>>,
    on_read: Option<Box<dyn FnMut(usize) + Send>>,
}

impl Read for Bytes {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = self.data.read(buf)?;
        if let Some(on_read) = &mut self.on_read {
            on_read(size);
        }
        Ok(size)
    }
}

impl Seek for Bytes {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.data.seek(from)
    }
}

impl ByteSource for Bytes {
    fn len(&self) -> Option<u64> {
        Some(self.data.get_ref().len() as u64)
    }

    fn is_live(&self) -> bool {
        false
    }
}

fn input(bytes: Vec<u8>, codec: Codec) -> Input {
    with_source(
        Bytes {
            data: Cursor::new(bytes),
            on_read: None,
        },
        codec,
    )
}

fn with_source(source: Bytes, codec: Codec) -> Input {
    let hint = AudioFormat {
        codec,
        sample_rate_hz: None,
        channels: None,
        bit_depth: None,
        bitrate_kbps: None,
    };
    (Box::new(source), hint)
}

fn tone() -> Input {
    input(wav(&sine(1000.0, 1.0, 48_000), 48_000, 1), Codec::Wav)
}

const RUN: Budget = Budget {
    allowed: true,
    threads: 1,
};
const PAUSE: Budget = Budget {
    allowed: false,
    threads: 1,
};

struct Kit {
    rt: Arc<FakeRuntime>,
    db: Db,
    source: SourceId,
    ids: Vec<TrackId>,
    budget: watch::Sender<Budget>,
}

impl Kit {
    fn new(n: usize, kind: SourceKind) -> Self {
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
        let source = rt
            .block_on(SourceRepo::new(db.clone()).add(
                SourceConfig {
                    id: SourceId(0),
                    kind,
                    name: "Music".into(),
                    enabled: true,
                    priority: 0,
                    base_url: None,
                    username: None,
                    options: Default::default(),
                },
                START,
            ))
            .unwrap();
        let mut tracks = library(74, n);
        for (i, t) in tracks.iter_mut().enumerate() {
            t.added_at = Some(START - (n - i) as i64 * 1000);
            t.cover_key = None;
            t.album = None;
            t.album_artist = None;
            t.gain.track_db = (i == 1).then_some(3.0);
        }
        let items = tracks.iter().map(|t| t.item.clone()).collect();
        let keyed = tracks
            .into_iter()
            .map(|remote| KeyedTrack {
                key: remote.item.clone(),
                sort_title: remote.title.clone(),
                artists: vec![],
                album: None,
                reading: String::new(),
                remote,
            })
            .collect();
        let repo = LibraryRepo::new(db.clone());
        rt.block_on(repo.upsert(source, keyed)).unwrap();
        let ids = rt.block_on(repo.item_tracks(source, items)).unwrap();
        Self {
            rt,
            db,
            source,
            ids,
            budget: watch::Sender::new(RUN),
        }
    }

    fn start(&self, open: impl Fn(TrackId) -> Option<Input> + Send + Sync + 'static) -> Analyzer {
        Analyzer::run(
            self.db.clone(),
            move |track| Box::pin(std::future::ready(open(track))),
            self.rt.clone(),
            self.budget.subscribe(),
        )
    }

    fn drain(&self, mut job: Analyzer) -> Vec<TrackId> {
        let mut done = Vec::new();
        while let Some(track) = self.rt.block_on(job.next()).unwrap() {
            done.push(track);
        }
        done
    }

    fn row(&self, index: usize) -> Option<TrackAnalysis> {
        self.rt
            .block_on(MediaRepo::new(self.db.clone()).analysis(self.ids[index]))
            .unwrap()
    }
}

fn peaks(samples: &[f32], rate: u32, channels: u16) -> Vec<u8> {
    let rt = FakeRuntime::new();
    let source = input(wav(samples, rate, channels), Codec::Wav);
    rt.block_on(measure_one(TrackId(1), source, rt.as_ref()))
        .unwrap()
        .peaks
        .unwrap()
}

#[test]
fn waveform_follows_both_channels_and_preserves_silence() {
    let samples: Vec<_> = (0..48_000)
        .flat_map(|i| {
            let x = if i < 24_000 { 0.01 } else { 0.5 };
            [x, -x]
        })
        .collect();
    let wave = peaks(&samples, 48_000, 2);
    assert_eq!(wave.len(), 400);
    assert!(wave[..200].iter().all(|&x| (1..100).contains(&x)));
    assert!(wave[200..].iter().all(|&x| x == 255));
    assert_eq!(peaks(&[0.0; 8000], 8000, 1), vec![0; 400]);
}

#[test]
fn waveform_of_two_frames() {
    let wave = peaks(&[0.0, 0.5], 8000, 1);
    assert_eq!(wave.len(), 400);
    assert_eq!(wave[..200], [0; 200]);
    assert_eq!(wave[200..], [255; 200]);
}

#[test]
fn waveform_includes_the_end_after_ten_minutes() {
    let mut samples = vec![0.0; 610_000];
    samples[600_000..].fill(0.5);
    let wave = peaks(&samples, 1000, 1);
    assert_eq!(wave.len(), 400);
    assert_eq!(wave[..392], [0; 392]);
    assert_eq!(wave[399], 255);
}

#[test]
fn same_song_other_codec_is_near() {
    let kit = Kit::new(3, SourceKind::Local);
    // The shipped MP3 is 64 kbps. Encode the same FLAC at 128 kbps too, without writing a file.
    let mp3 = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(fixture("sine-1.flac"))
        .args(["-c:a", "libmp3lame", "-b:a", "128k", "-f", "mp3", "pipe:1"])
        .output()
        .expect("fixture encoder");
    assert!(mp3.status.success(), "{}", String::from_utf8_lossy(&mp3.stderr));
    let ids = kit.ids.clone();
    let job = kit.start(move |id| {
        Some(if id == ids[0] {
            input(std::fs::read(fixture("sine-1.flac")).unwrap(), Codec::Flac)
        } else if id == ids[1] {
            input(mp3.stdout.clone(), Codec::Mp3)
        } else {
            input(std::fs::read(fixture("sine-1.mp3")).unwrap(), Codec::Mp3)
        })
    });
    assert_eq!(kit.drain(job).len(), 3);
    let stored = |i| Features::from_le_bytes(&kit.row(i).unwrap().features.unwrap()).unwrap();
    let original = stored(0);
    assert_eq!(distance(&original, &original), 0.0);
    let mut noise = 37_u32;
    let hiss: Vec<_> = (0..66_150)
        .map(|_| {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            noise as f32 / u32::MAX as f32 - 0.5
        })
        .collect();
    for other in [features(&hiss), features(&sine(8500.0, 3.0, 22_050))] {
        assert!(other.0.is_some());
        for encoded in [stored(1), stored(2)] {
            let near = distance(&original, &encoded);
            assert!(near < distance(&original, &other));
            assert!(near < distance(&encoded, &other));
        }
    }
}

#[test]
fn loudness_matches_reference() {
    // A 1 kHz stereo sine at -20 dBFS peak measures -20 LUFS (BS.1770).
    let samples: Vec<_> = sine(1000.0, 3.0, 48_000)
        .into_iter()
        .flat_map(|x| [x * 0.2; 2])
        .collect();
    let level = loudness(&samples, 48_000, 2);
    assert!((level.lufs + 20.0).abs() < 0.2);
    assert!((level.gain_db() - 2.0).abs() < 0.2);
    assert!((level.peak - 0.1).abs() < 0.0001);

    let kit = Kit::new(2, SourceKind::Local);
    let job = kit.start(move |_| Some(input(wav(&samples, 48_000, 2), Codec::Wav)));
    assert_eq!(kit.drain(job).len(), 2);
    let tracks = kit
        .rt
        .block_on(LibraryRepo::new(kit.db.clone()).tracks_by_ids(kit.ids.clone()))
        .unwrap();
    for (i, id) in kit.ids.iter().enumerate() {
        let track = tracks.iter().find(|t| t.id == *id).unwrap();
        let gain = track.versions[0].gain.track_db.unwrap();
        assert!((gain - if i == 0 { 2.0 } else { 3.0 }).abs() < 0.2);
    }
}

#[test]
fn pauses_for_playback_and_battery() {
    let kit = Kit::new(1, SourceKind::Local);
    kit.budget.send_replace(PAUSE);
    let platform = FakePlatform::new();
    let starts = Arc::new(AtomicUsize::new(0));
    let attempts = starts.clone();
    let budget = kit.budget.clone();
    let device = platform.clone();
    let bytes_read = Arc::new(AtomicUsize::new(0));
    let count = bytes_read.clone();
    let job = kit.start(move |_| {
        if attempts.fetch_add(1, Ordering::SeqCst) != 0 {
            return Some(tone());
        }
        let count = count.clone();
        let device = device.clone();
        let budget = budget.clone();
        let source = Bytes {
            data: Cursor::new(wav(&sine(1000.0, 10.0, 48_000), 48_000, 1)),
            on_read: Some(Box::new(move |size| {
                if count.fetch_add(size, Ordering::SeqCst) + size >= 128 * 1024 {
                    device.set_battery(Some(Battery {
                        percent: 4,
                        charging: false,
                    }));
                    if device.battery().borrow().is_some_and(|b| !b.charging && b.percent < 10) {
                        budget.send_replace(PAUSE);
                    }
                }
            })),
        };
        Some(with_source(source, Codec::Wav))
    });
    kit.rt.advance_ms(1000);
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    kit.budget.send_replace(RUN);
    kit.rt.advance_ms(1000);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!((128 * 1024..256 * 1024).contains(&bytes_read.load(Ordering::SeqCst)));
    assert!(kit.row(0).is_none());
    platform.set_battery(None);
    kit.budget.send_replace(Budget {
        allowed: true,
        threads: 2,
    });
    assert_eq!(kit.drain(job), kit.ids);
    assert_eq!(starts.load(Ordering::SeqCst), 2);
    assert!(kit.row(0).unwrap().loudness_lufs.is_some());
}

#[test]
fn resumes_where_it_stopped() {
    let kit = Kit::new(2, SourceKind::Local);
    let older = kit.ids[0];
    let budget = kit.budget.clone();
    let mut job = kit.start(move |track| {
        if track == older {
            budget.send_replace(PAUSE);
        }
        Some(tone())
    });
    assert_eq!(kit.rt.block_on(job.next()).unwrap(), Some(kit.ids[1]));
    drop(job);
    kit.budget.send_replace(RUN);
    let job = kit.start(move |track| {
        assert_eq!(track, older);
        Some(tone())
    });
    assert_eq!(kit.drain(job), [older]);
    let mut row = kit.row(1).unwrap();
    row.algo_version = ALGO_VERSION - 1;
    kit.rt
        .block_on(MediaRepo::new(kit.db.clone()).save_analysis(row))
        .unwrap();
    assert_eq!(kit.drain(kit.start(|_| Some(tone()))), [kit.ids[1]]);
    assert_eq!(kit.row(1).unwrap().algo_version, ALGO_VERSION);
}

#[test]
fn server_tracks_only_if_cached() {
    let kit = Kit::new(2, SourceKind::Subsonic);
    // A server's own path is never sufficient, even when it looks like a local path.
    assert!(kit.drain(kit.start(|_| panic!("online track requested"))).is_empty());
    let cached = kit.ids[0];
    kit.rt
        .block_on(kit.db.write("test.download", move |tx| {
            tx.execute(
                "INSERT INTO downloads(version_id, state, quality, path, created_at) \
             SELECT id, 'done', 'original', 'cache/song', 0 FROM track_versions WHERE track_id = ?1",
                [cached.0],
            )?;
            Ok(())
        }))
        .unwrap();
    assert!(kit.drain(kit.start(|_| None)).is_empty());
    assert!(kit.row(0).is_none());
    let job = kit.start(move |track| {
        assert_eq!(track, cached);
        Some(tone())
    });
    assert_eq!(kit.drain(job), [cached]);
    assert!(kit.row(0).unwrap().features.is_some());
    assert!(kit.row(1).is_none());
}

#[test]
fn broken_file_is_not_tried_again() {
    let kit = Kit::new(1, SourceKind::Local);
    let job = kit.start(|_| Some(input(vec![0; 256], Codec::Flac)));
    assert_eq!(kit.drain(job), kit.ids);
    let row = kit.row(0).unwrap();
    assert_eq!(row.algo_version, ALGO_VERSION);
    assert!(row.features.is_none() && row.loudness_lufs.is_none());
    assert!(kit.drain(kit.start(|_| panic!("reopened corrupt file"))).is_empty());
}

#[test]
fn played_songs_first() {
    let kit = Kit::new(4, SourceKind::Local);
    for (i, started_at) in [(1, START - 5000), (0, START - 1000)] {
        kit.rt
            .block_on(StateRepo::new(kit.db.clone()).record_play(PlayRecord {
                track: kit.ids[i],
                source: Some(kit.source),
                started_at,
                played_ms: 480_000,
                completed: true,
                device: "desk".into(),
            }))
            .unwrap();
    }
    assert_eq!(
        kit.drain(kit.start(|_| Some(tone()))),
        [kit.ids[0], kit.ids[1], kit.ids[3], kit.ids[2]]
    );
}
