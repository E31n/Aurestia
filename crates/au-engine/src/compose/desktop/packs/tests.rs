use std::io::Write;

use au_net::http::NetConfig;
use au_platform::runtime::TokioRuntime;
use zip::write::SimpleFileOptions;

use super::*;

fn archive(names: &[&str]) -> (Entry, Vec<u8>) {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in names {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(b"data").unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    (
        Entry {
            bytes: bytes.len() as u64,
            sha256: digest(&bytes),
        },
        bytes,
    )
}

#[test]
fn reject_unsafe_incomplete_and_corrupt_archives_before_publishing() {
    let temp = tempfile::tempdir().unwrap();
    for name in [
        "../outside",
        "folder/file",
        "C:escape",
        "folder\\file",
        ".complete",
        "missing-model",
    ] {
        let (entry, bytes) = archive(&[name]);
        assert!(extract(temp.path(), &entry, &bytes, false).is_err());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }
    let (entry, mut bytes) = archive(&["model.json", "skeleton.skel", "skeleton.atlas", "page0.webp"]);
    bytes[0] ^= 1;
    assert!(extract(temp.path(), &entry, &bytes, false).is_err());
    bytes[0] ^= 1;
    let path = extract(temp.path(), &entry, &bytes, false).unwrap();
    assert!(path.join(".complete").is_file());
}

#[tokio::test]
async fn local_install_works_offline_and_survives_restart() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("installed");
    let (entry, bytes) = archive(&["model.json", "skeleton.skel", "skeleton.atlas", "page0.webp"]);
    let manifest = serde_json::json!({
        "base":"https://example.invalid/",
        "packs":{"char_test": {"bytes":entry.bytes,"sha256":entry.sha256},
                 "char_invalid": {"bytes":1,"sha256":"../escape"}}
    });
    fs::write(temp.path().join("catalog.json"), manifest.to_string()).unwrap();
    let rt = TokioRuntime::new().unwrap();
    let net = Net::new(NetConfig::new(), rt.clone());
    net.set_offline_only(true);
    let open = || Packs::from_source(root.clone(), net.clone(), rt.clone(), Some(temp.path().to_owned()));
    let packs = open();
    assert_eq!(packs.items().count(), 1);
    assert!(packs.install("char_test".into()).await.is_none());
    let file = packs.local(&entry);
    fs::write(&file, bytes).unwrap();
    let path = packs.install("char_test".into()).await.unwrap();
    fs::remove_file(file).unwrap();
    assert_eq!(open().items().next().unwrap().3, Some(path));
}

#[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
#[tokio::test]
#[ignore = "requires locally prepared AURESTIA_PACKS_DIR"]
async fn install_real_content() {
    use crate::compose::readings::Embedded;
    use au_contracts::library::Readings;
    let source = PathBuf::from(std::env::var_os("AURESTIA_PACKS_DIR").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let rt = TokioRuntime::new().unwrap();
    let net = Net::new(NetConfig::new(), rt.clone());
    net.set_offline_only(true);
    let packs = Packs::from_source(temp.path().to_owned(), net, rt.clone(), Some(source));
    let readings = Embedded::default();
    assert_eq!(readings.for_search("東京"), "dongjing");
    assert!(packs.items().any(|(id, ..)| id == "ja"));
    for (id, _, local, _) in packs.items() {
        assert!(local);
        let path = packs.install(id.clone()).await.unwrap_or_else(|| panic!("failed {id}"));
        assert!(path.join(".complete").is_file());
        if id == "ja" {
            assert_eq!(readings.for_search("東京"), "dongjing");
            readings.select(Some(Arc::new(
                au_lyrics::ja::Japanese::load(au_lyrics::ja::DictSource::Directory(path)).unwrap(),
            )));
        }
    }
    assert_eq!(readings.for_search("東京"), "tokyo dongjing");
}
