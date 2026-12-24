//! Covers and lyrics of local files.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use au_contracts::ids::SourceId;
use au_contracts::provider::MediaProvider;
use au_contracts::rt::Runtime;
use au_provider_local::{LocalProvider, Root};
use au_testkit::audio_files::fixture;
use au_testkit::{FakeRuntime, FakeSink};

const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d,
    0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[cfg(windows)]
fn fs_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy().replace('/', "\\");
    if text.starts_with("\\\\?\\") {
        return PathBuf::from(text);
    }
    if let Some(rest) = text.strip_prefix("\\\\") {
        return PathBuf::from(format!("\\\\?\\UNC\\{rest}"));
    }
    PathBuf::from(format!("\\\\?\\{text}"))
}

#[cfg(not(windows))]
fn fs_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn covers_and_lyrics_follow_the_item() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let album = root.join("album");
    fs::create_dir_all(fs_path(&album)).unwrap();
    fs::write(
        fs_path(&album.join("song.flac")),
        fs::read(fixture("sine-1.flac")).unwrap(),
    )
    .unwrap();
    fs::write(fs_path(&album.join("cover.png")), PNG).unwrap();
    fs::write(fs_path(&album.join("song.lrc")), b"[00:01.00]la la\n").unwrap();

    let rt: Arc<dyn Runtime> = FakeRuntime::new();
    let provider = LocalProvider::new(
        SourceId(8),
        vec![Root {
            id: "music".into(),
            path: root,
        }],
        rt,
    );
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    let tracks: Vec<_> = sink.batches()[0].upserts.clone();
    assert_eq!(tracks.len(), 1);
    let track = &tracks[0];
    assert_eq!(track.item, "music/album/song.flac");
    let key = track.cover_key.clone().expect("folder cover gives a key");
    assert_eq!(key, track.item);
    assert_eq!(provider.cover(&key, 128).await.unwrap().as_slice(), PNG);
    let lyrics = provider.lyrics(&track.item).await.unwrap();
    assert!(lyrics.iter().any(|raw| raw.body.contains("la la")));
}
