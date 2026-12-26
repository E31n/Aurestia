//! Scanning folders on this computer.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use au_contracts::error::ErrorCode;
use au_contracts::ids::SourceId;
use au_contracts::provider::{MediaProvider, RemoteTrack, ScanSink, StreamRequest, StreamSource};
use au_contracts::rt::Runtime;
use au_provider_local::{LocalProvider, Root};
use au_testkit::audio_files::{fixture, sine, wav};
use au_testkit::{FakeRuntime, FakeSink};

const SOURCE: SourceId = SourceId(7);

fn provider(roots: Vec<Root>) -> LocalProvider {
    let rt: Arc<dyn Runtime> = FakeRuntime::new();
    LocalProvider::new(SOURCE, roots, rt)
}

#[cfg(windows)]
fn fs_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy().replace('/', "\\");
    if text.starts_with("\\\\?\\") || text.starts_with("\\\\.\\") {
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

fn copy_fixture(name: &str, destination: &Path) {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(fs_path(parent)).unwrap();
    }
    let bytes = fs::read(fixture(name)).unwrap();
    fs::write(fs_path(destination), bytes).unwrap();
}

fn upserts(sink: &FakeSink, from: usize) -> Vec<RemoteTrack> {
    sink.batches()[from..]
        .iter()
        .flat_map(|batch| batch.upserts.iter().cloned())
        .collect()
}

fn removed(sink: &FakeSink, from: usize) -> Vec<String> {
    sink.batches()[from..]
        .iter()
        .flat_map(|batch| batch.removed.iter().cloned())
        .collect()
}

fn id3v23(frames: &[(&str, &str)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (id, value) in frames {
        let size = u32::try_from(1 + value.len()).unwrap();
        body.extend_from_slice(id.as_bytes());
        body.extend_from_slice(&size.to_be_bytes());
        body.extend_from_slice(&[0, 0]);
        body.push(0);
        body.extend_from_slice(value.as_bytes());
    }
    let size = u32::try_from(body.len()).unwrap();
    let mut tag = Vec::with_capacity(10 + body.len());
    tag.extend_from_slice(b"ID3");
    tag.extend_from_slice(&[3, 0, 0]);
    tag.push(((size >> 21) & 0x7f) as u8);
    tag.push(((size >> 14) & 0x7f) as u8);
    tag.push(((size >> 7) & 0x7f) as u8);
    tag.push((size & 0x7f) as u8);
    tag.extend_from_slice(&body);
    tag
}

fn tagged_mp3(title: &str, artist: &str, album: &str) -> Vec<u8> {
    let source = fs::read(fixture("sine-1.mp3")).unwrap();
    let audio = if source.starts_with(b"ID3") && source.len() >= 10 {
        let size = (usize::from(source[6] & 0x7f) << 21)
            | (usize::from(source[7] & 0x7f) << 14)
            | (usize::from(source[8] & 0x7f) << 7)
            | usize::from(source[9] & 0x7f);
        source.get(10 + size..).unwrap_or(&source[..])
    } else {
        source.as_slice()
    };
    let mut out = id3v23(&[("TIT2", title), ("TPE1", artist), ("TALB", album)]);
    out.extend_from_slice(audio);
    out
}

#[cfg(windows)]
fn link_dir(target: &Path, link: &Path) {
    let output = std::process::Command::new("cmd")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "mklink failed: {stderr}");
}

#[cfg(unix)]
fn link_dir(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(windows)]
fn unlink_dir(link: &Path) {
    fs::remove_dir(link).unwrap();
}

#[cfg(unix)]
fn unlink_dir(link: &Path) {
    fs::remove_file(link).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_and_unicode_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();

    let mut parts = Vec::new();
    let mut long_dir = root.clone();
    for index in 0..24 {
        let part = format!("folder-{index:02}-abcdefgh");
        parts.push(part.clone());
        long_dir.push(&part);
    }
    copy_fixture("sine-1.flac", &long_dir.join("long.flac"));
    let long_rel = format!("{}/long.flac", parts.join("/"));
    assert!(long_rel.len() > 300);

    let emoji = "\u{1F3B5}";
    let emoji_dir = root.join(format!("{emoji} music"));
    copy_fixture("sine-1.flac", &emoji_dir.join(format!("sine {emoji}.flac")));

    let dots_dir = root.join("Trailing...");
    copy_fixture("sine-1.flac", &dots_dir.join("dots.flac"));

    let nfd = "caf\u{0065}\u{0301}.flac";
    copy_fixture("sine-1.flac", &root.join(nfd));

    let provider = provider(vec![Root {
        id: "music".into(),
        path: root.clone(),
    }]);
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    let items: BTreeSet<String> = upserts(&sink, 0).into_iter().map(|track| track.item).collect();
    let expected = [
        format!("music/{long_rel}"),
        format!("music/{emoji} music/sine {emoji}.flac"),
        "music/Trailing.../dots.flac".to_string(),
        format!("music/{nfd}"),
    ];
    assert_eq!(items.len(), expected.len(), "{items:?}");
    for item in &expected {
        assert!(items.contains(item), "missing {item}");
    }
    assert!(expected[3].contains('\u{0301}'));

    let request = StreamRequest {
        max_kbps: None,
        accept: Vec::new(),
        start_ms: 0,
    };
    let fixture_len = fs::metadata(fixture("sine-1.flac")).unwrap().len();
    for item in &expected {
        match provider.resolve(item, &request).await.unwrap() {
            StreamSource::File { path } => {
                assert_eq!(fs::metadata(&path).unwrap().len(), fixture_len, "{item}");
                let meta = au_meta::read::read_file(Path::new(&path)).unwrap();
                assert!(meta.track.duration_ms > 0, "{item}");
            }
            other => panic!("unexpected stream source: {other:?}"),
        }
    }

    fs::remove_dir_all(fs_path(&root)).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreadable_known_file_is_still_present_and_retried() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one.flac");
    copy_fixture("sine-1.flac", &path);
    let provider = provider(vec![Root {
        id: "music".into(),
        path: dir.path().to_path_buf(),
    }]);
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    let initial = sink.known().await.unwrap();
    assert!(initial.contains_key("music/one.flac"));
    fs::write(&path, [0; 16 * 1024]).unwrap();
    for _ in 0..2 {
        provider.scan(None, &mut sink).await.unwrap();
    }
    assert_eq!(sink.seen(), ["music/one.flac", "music/one.flac"]);
    assert_eq!(sink.known().await.unwrap(), initial);
    assert!(removed(&sink, 0).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unchanged_folders_are_not_reread() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    copy_fixture("sine-1.flac", &root.join("album/one.flac"));
    copy_fixture("sine-2.flac", &root.join("album/two.flac"));
    let provider = provider(vec![Root {
        id: "music".into(),
        path: root.clone(),
    }]);
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    assert_eq!(upserts(&sink, 0).len(), 2);
    let batches = sink.batches().len();

    for name in ["one.flac", "two.flac"] {
        let path = fs_path(&root.join("album").join(name));
        let metadata = fs::metadata(&path).unwrap();
        let modified = metadata.modified().unwrap();
        let length = usize::try_from(metadata.len()).unwrap();
        let mut file = OpenOptions::new().write(true).open(&path).unwrap();
        file.write_all(&vec![0_u8; length]).unwrap();
        file.sync_all().unwrap();
        file.set_modified(modified).unwrap();
    }

    provider.scan(None, &mut sink).await.unwrap();
    assert_eq!(sink.batches().len(), batches, "an unchanged folder was opened");
    let seen: BTreeSet<String> = sink.seen().iter().cloned().collect();
    assert_eq!(
        seen,
        BTreeSet::from(["music/album/one.flac".to_string(), "music/album/two.flac".to_string()])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn third_artist_makes_a_compilation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let album = root.join("album");
    fs::create_dir_all(fs_path(&album)).unwrap();
    let write = |name: &str, artist: &str| {
        let bytes = tagged_mp3(&format!("Song by {artist}"), artist, "Mixed Album");
        fs::write(fs_path(&album.join(name)), bytes).unwrap();
    };
    write("a.mp3", "Artist A");
    write("b.mp3", "Artist B");

    let provider = provider(vec![Root {
        id: "m".into(),
        path: root.clone(),
    }]);
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    let two = upserts(&sink, 0);
    assert_eq!(two.len(), 2);
    assert!(two.iter().all(|track| track.compilation == Some(false)));

    let split = sink.batches().len();
    write("c.mp3", "Artist C");
    provider.scan(None, &mut sink).await.unwrap();
    let three = upserts(&sink, split);
    assert_eq!(three.len(), 3);
    assert!(three.iter().all(|track| track.compilation == Some(true)));

    let split = sink.batches().len();
    fs::remove_file(fs_path(&album.join("c.mp3"))).unwrap();
    provider.scan(None, &mut sink).await.unwrap();
    let back = upserts(&sink, split);
    assert_eq!(back.len(), 2);
    assert!(back.iter().all(|track| track.compilation == Some(false)));
    assert_eq!(removed(&sink, split), vec!["m/album/c.mp3".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_name_in_two_folders() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let third = tempfile::tempdir().unwrap();
    copy_fixture("sine-1.flac", &first.path().join("Album/01.flac"));
    copy_fixture("sine-2.flac", &second.path().join("Album/01.flac"));
    copy_fixture("sine-1.flac", &third.path().join("Album/01.flac"));

    let before_move = provider(vec![
        Root {
            id: "a".into(),
            path: first.path().to_path_buf(),
        },
        Root {
            id: "b".into(),
            path: second.path().to_path_buf(),
        },
    ]);
    let mut sink = FakeSink::new();
    before_move.scan(None, &mut sink).await.unwrap();
    let expected: BTreeSet<String> = upserts(&sink, 0).into_iter().map(|track| track.item).collect();
    assert_eq!(
        expected,
        BTreeSet::from(["a/Album/01.flac".to_string(), "b/Album/01.flac".to_string()])
    );

    let split = sink.batches().len();
    let after_move = provider(vec![
        Root {
            id: "a".into(),
            path: third.path().to_path_buf(),
        },
        Root {
            id: "b".into(),
            path: second.path().to_path_buf(),
        },
    ]);
    after_move.scan(None, &mut sink).await.unwrap();
    let mut kept: BTreeSet<String> = upserts(&sink, split).into_iter().map(|track| track.item).collect();
    kept.extend(sink.seen().iter().cloned());
    assert_eq!(kept, expected);
    assert!(removed(&sink, split).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unplugged_drive_is_offline_not_empty() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("drive");
    copy_fixture("sine-1.flac", &root.join("song.flac"));
    let provider = provider(vec![Root {
        id: "music".into(),
        path: root.clone(),
    }]);
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    let expected: BTreeSet<String> = upserts(&sink, 0).into_iter().map(|track| track.item).collect();
    let batches = sink.batches().len();

    fs::remove_dir_all(fs_path(&root)).unwrap();
    let error = provider.scan(None, &mut sink).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Offline);
    assert_eq!(sink.batches().len(), batches);
    let known: BTreeSet<String> = sink.known().await.unwrap().into_keys().collect();
    assert_eq!(known, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn links_do_not_loop() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    copy_fixture("sine-1.flac", &root.join("album/song.flac"));
    let same = root.join("z-link");
    let parent = root.join("zz-parent-loop");
    link_dir(&root.join("album"), &same);
    link_dir(&root, &parent);

    let provider = provider(vec![Root {
        id: "music".into(),
        path: root.clone(),
    }]);
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    let items: Vec<String> = upserts(&sink, 0).into_iter().map(|track| track.item).collect();
    assert_eq!(items, vec!["music/album/song.flac".to_string()]);

    unlink_dir(&same);
    unlink_dir(&parent);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skips_junk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    copy_fixture("sine-1.flac", &root.join("good.flac"));
    copy_fixture("sine-1.flac", &root.join(".hidden/song.flac"));
    copy_fixture("sine-1.flac", &root.join(".hidden.flac"));
    copy_fixture("sine-1.flac", &root.join("blocked/song.flac"));
    copy_fixture("sine-1.flac", &root.join("blocked/inner/song.flac"));
    fs::write(fs_path(&root.join("blocked/.nomedia")), b"").unwrap();
    let tiny = wav(&sine(440.0, 0.02, 8_000), 8_000, 1);
    assert!(tiny.len() < 10 * 1024);
    fs::write(fs_path(&root.join("tiny.wav")), tiny).unwrap();

    let provider = provider(vec![Root {
        id: "music".into(),
        path: root.clone(),
    }]);
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    let items: BTreeSet<String> = upserts(&sink, 0).into_iter().map(|track| track.item).collect();
    assert_eq!(items, BTreeSet::from(["music/good.flac".to_string()]));
}
