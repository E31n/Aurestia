use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use au_contracts::audio::{DspSettings, EqCurve};
use au_contracts::engine::{TrackFilter, TrackSort, TrackSortKey};
use au_contracts::ids::SourceId;
use au_contracts::provider::RemoteTrack;
use au_dsp::chain::{Block, Chain};
use au_library::matching::key_track;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_testkit::FakeRuntime;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

const BATCH: usize = 500;
const TRACKS: usize = 10_000;
const AUDIO_PERIOD: Duration = Duration::from_millis(10);

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Isolate cross-thread frees from SQLite and disk latency. Keep the backlog bounded.
async fn handoff() -> Result<Duration> {
    let payload = Arc::new(serde_json::to_vec(&au_testkit::library(7, 100))?);
    let (tx, mut rx) = mpsc::channel::<Vec<RemoteTrack>>(8);
    let consumer = tokio::task::spawn_blocking(move || {
        let mut consumed = 0;
        while let Some(batch) = rx.blocking_recv() {
            consumed += black_box(batch).len();
        }
        consumed
    });
    let start = Instant::now();
    let mut producers = JoinSet::new();
    for _ in 0..4 {
        let tx = tx.clone();
        let payload = payload.clone();
        producers.spawn(async move {
            for _ in 0..1_000 {
                let batch = serde_json::from_slice(&payload)?;
                tx.send(batch).await.map_err(|_| "consumer stopped")?;
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        });
    }
    drop(tx);
    while let Some(done) = producers.join_next().await {
        done?.map_err(|e| e.to_string())?;
    }
    assert_eq!(consumer.await?, 400_000);
    Ok(start.elapsed())
}

// Measure DSP work only. A device callback, decoder and scheduler delays are outside this probe.
fn audio(stop: std::sync::mpsc::Receiver<()>) -> Vec<Duration> {
    let mut eq = EqCurve::flat();
    for band in &mut eq.bands {
        band.gain_db = 1.0;
    }
    let mut chain = Chain::new(
        &DspSettings {
            eq: Some(eq),
            ..DspSettings::default()
        },
        48_000,
        2,
    );
    let mut times = Vec::with_capacity(2048);
    loop {
        let mut samples = [0.125; 960];
        let start = Instant::now();
        chain.process(Block {
            samples: &mut samples,
            channels: 2,
            sample_rate: 48_000,
        });
        black_box(&samples);
        let elapsed = start.elapsed();
        times.push(elapsed);
        if !matches!(
            stop.recv_timeout(AUDIO_PERIOD.saturating_sub(elapsed)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ) {
            return times;
        }
    }
}

fn p95(times: &mut [Duration]) -> f64 {
    times.sort_unstable();
    times[(times.len() * 95).div_ceil(100) - 1].as_secs_f64() * 1000.0
}

pub async fn run() -> Result<Value> {
    let dir = tempfile::tempdir()?;
    // The in-memory store executes inline and would hide the writer handoff.
    let db = Db::open(
        DbConfig {
            location: DbLocation::File(dir.path().join("library.db")),
            readers: 4,
        },
        FakeRuntime::new(),
    )
    .await?;
    let source = db
        .write("bench-source", |tx| {
            tx.execute(
                "INSERT INTO sources(kind, name, created_at) VALUES ('local', 'Bench', 0)",
                [],
            )?;
            Ok(SourceId(tx.last_insert_rowid()))
        })
        .await?;
    let repo = LibraryRepo::new(db);
    let mut tracks = au_testkit::library(7, TRACKS + BATCH).into_iter();
    let keyed = move |track: RemoteTrack| key_track(source, &track, None);
    repo.upsert(source, tracks.by_ref().take(BATCH).map(keyed).collect())
        .await?;
    let (stop, stopped) = std::sync::mpsc::channel();
    let audio = tokio::task::spawn_blocking(move || audio(stopped));
    let writer = repo.clone();
    let start = Instant::now();
    let import = tokio::spawn(async move {
        let mut count = 0;
        for _ in 0..TRACKS / BATCH {
            let batch = tracks.by_ref().take(BATCH).map(keyed).collect();
            count += writer.upsert(source, batch).await?.new_versions;
        }
        Ok::<_, au_contracts::error::CoreError>((count, start.elapsed()))
    });
    let sort = TrackSort {
        by: TrackSortKey::Title,
        descending: false,
    };
    let mut pages = Vec::new();
    while !import.is_finished() {
        let start = Instant::now();
        let page = repo.tracks(TrackFilter::All, sort, 0, 100).await?;
        assert_eq!(page.items.len(), 100);
        drop(page);
        pages.push(start.elapsed());
        tokio::time::sleep(Duration::from_millis(8)).await;
    }
    let (count, elapsed) = import.await??;
    assert_eq!(count as usize, TRACKS);
    drop(stop);
    let mut blocks = audio.await?;
    assert!(!pages.is_empty() && !blocks.is_empty());
    drop(repo);
    dir.close()?;
    let handoff = handoff().await?;
    Ok(json!({
        "allocator": if cfg!(feature = "bench-mimalloc") { "mimalloc" } else { "system" },
        "import_ms": elapsed.as_secs_f64() * 1000.0,
        "page_p95_ms": p95(&mut pages),
        "pages": pages.len(),
        "dsp_p95_us": p95(&mut blocks) * 1000.0,
        "blocks": blocks.len(),
        "over_budget": blocks.iter().filter(|&&t| t > AUDIO_PERIOD).count(),
        "handoff_ms": handoff.as_secs_f64() * 1000.0,
    }))
}
