use super::super::packs::digest;
use super::*;
use au_contracts::library::Readings;
use au_net::http::NetConfig;
use au_platform::runtime::TokioRuntime;
use std::io::Cursor;

#[test]
fn archive_cancellation_discards_partial_files() {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .start_file("lindera-ipadic/dict.words", zip::write::SimpleFileOptions::default())
        .unwrap();
    archive.write_all(&vec![1; 150_000]).unwrap();
    let bytes = archive.finish().unwrap().into_inner();
    let limit = bytes.len() as u64;
    let hash = digest(&bytes);
    let root = tempfile::tempdir().unwrap();
    let calls = std::cell::Cell::new(0);
    let result = unpack(root.path(), limit, &hash, bytes, || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    });
    assert_eq!(result.unwrap_err(), CANCELLED);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    assert_eq!(unpack(root.path(), limit, &hash, vec![], || false).unwrap_err(), BAD);
}

async fn open(paths: &Paths, offline: bool) -> Arc<Dictionaries> {
    let rt = TokioRuntime::new().unwrap();
    let net = Net::new(NetConfig::new(), rt.clone());
    net.set_offline_only(offline);
    let packs = Packs::open(paths.data.join("packs"), net.clone(), rt.clone());
    Dictionaries::open(paths, net, rt, Arc::default(), packs).await
}

#[tokio::test]
async fn fresh_profile_stays_empty_and_late_requests_cannot_select() {
    let temp = tempfile::tempdir().unwrap();
    let paths = Paths::portable(temp.path());
    let manager = open(&paths, true).await;
    assert_eq!(manager.status(), ([false, false], None));
    assert!(!manager.root.exists());
    assert_eq!(manager.request(1, Action::Install).await, Err(ErrorCode::Offline));
    assert_eq!(manager.status(), ([false, false], None));
    let lock = manager.serial.lock().await;
    let first = manager.request(1, Action::Use);
    let last = manager.request(0, Action::TurnOff);
    drop(lock);
    last.await.unwrap();
    first.await.unwrap();
    assert_eq!(open(&paths, true).await.status(), ([false, false], None));
}

#[tokio::test]
#[ignore = "requires network access and space for both real dictionaries"]
async fn pinned_installs_switch_restart_and_remove() {
    au_net::http::install_crypto_provider();
    let temp = tempfile::tempdir().unwrap();
    let paths = Paths::portable(temp.path());
    let manager = open(&paths, false).await;
    for (index, pin) in PINS.iter().enumerate() {
        manager.request(index, Action::Install).await.unwrap();
        assert!(manager.root.join(pin.hash).join("NOTICE.txt").is_file());
        assert_eq!(manager.status().1, None);
    }
    for index in [0, 1] {
        manager.request(index, Action::Use).await.unwrap();
        assert_eq!(manager.status().1, Some(index));
        assert!(manager.reader.for_search("東京").starts_with("tokyo"));
        if index == 1 {
            let j = manager.reader.japanese().unwrap();
            assert_eq!(j.romaji("泣いたけど来た"), "naitakedo kita");
            assert_eq!(j.romaji("車で来た"), "kuruma de kita");
        }
    }
    drop(manager);
    let manager = open(&paths, true).await;
    assert_eq!(manager.status(), ([true, true], Some(1)));
    manager.request(0, Action::Remove).await.unwrap();
    assert_eq!(manager.status(), ([false, true], Some(1)));
    manager.request(1, Action::TurnOff).await.unwrap();
    drop(manager);
    let manager = open(&paths, true).await;
    assert_eq!(manager.status(), ([false, true], None));
    manager.request(1, Action::Use).await.unwrap();
    manager.request(1, Action::Remove).await.unwrap();
    assert_eq!(manager.reader.for_search("東京"), "dongjing");
    assert_eq!(manager.status(), ([false, false], None));
}
