//! Watching folders for changes.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use au_contracts::ids::SourceId;
use au_contracts::rt::Runtime;
use au_provider_local::{LocalProvider, Root};
use au_testkit::FakeRuntime;
use au_testkit::audio_files::fixture;

fn watch_provider(root: &Path) -> LocalProvider {
    let rt: Arc<dyn Runtime> = FakeRuntime::new();
    LocalProvider::new(
        SourceId(9),
        vec![Root {
            id: "music".into(),
            path: root.to_path_buf(),
        }],
        rt,
    )
}

fn fixture_bytes() -> Vec<u8> {
    std::fs::read(fixture("sine-1.flac")).unwrap()
}

fn forward(mut rx: tokio::sync::mpsc::Receiver<Vec<PathBuf>>) -> std::sync::mpsc::Receiver<Vec<PathBuf>> {
    let (tx, out) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Some(batch) = rx.blocking_recv() {
            if tx.send(batch).is_err() {
                break;
            }
        }
    });
    out
}

fn recv_batch(rx: &std::sync::mpsc::Receiver<Vec<PathBuf>>, limit: Duration) -> Vec<PathBuf> {
    rx.recv_timeout(limit).expect("no change was reported in time")
}

fn occurrences(paths: &[PathBuf], wanted: &Path) -> usize {
    paths.iter().filter(|path| path.as_path() == wanted).count()
}

fn assert_unique(paths: &[PathBuf]) {
    let unique: BTreeSet<&PathBuf> = paths.iter().collect();
    assert_eq!(unique.len(), paths.len(), "a path was reported twice: {paths:?}");
}

#[test]
fn change_feed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let provider = watch_provider(&root);
    let events = forward(provider.watch());
    let limit = Duration::from_secs(8);
    let track = root.join("track.flac");

    std::fs::write(&track, fixture_bytes()).unwrap();
    let added = recv_batch(&events, limit);
    assert_eq!(occurrences(&added, &track), 1, "add: {added:?}");
    assert_unique(&added);

    let mut edited = fixture_bytes();
    edited.extend_from_slice(b"more");
    std::fs::write(&track, edited).unwrap();
    let changed = recv_batch(&events, limit);
    assert_eq!(occurrences(&changed, &track), 1, "edit: {changed:?}");
    assert_unique(&changed);

    let renamed = root.join("renamed.flac");
    std::fs::rename(&track, &renamed).unwrap();
    let moved = recv_batch(&events, limit);
    assert_eq!(occurrences(&moved, &renamed), 1, "rename: {moved:?}");
    assert_unique(&moved);

    std::fs::remove_file(&renamed).unwrap();
    let gone = recv_batch(&events, limit);
    assert_eq!(occurrences(&gone, &renamed), 1, "delete: {gone:?}");
    assert_unique(&gone);
}

#[test]
fn watcher_failure_falls_back_to_periodic_rescan() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("not-there");
    let fake = FakeRuntime::new();
    let rt: Arc<dyn Runtime> = fake.clone();
    let provider = LocalProvider::new(
        SourceId(9),
        vec![Root {
            id: "music".into(),
            path: missing.clone(),
        }],
        rt,
    );
    let mut rx = provider.watch();
    fake.advance_ms(30 * 60 * 1000);
    let batch = fake.block_on(rx.recv()).expect("a rescan message");
    assert_eq!(batch, vec![missing]);
}
