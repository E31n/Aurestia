//! Theme packs stay inert until confirmation, including settings from other widgets.
#![cfg(test)]

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use au_contracts::home::{ArtRef, HomeDoc, Skin};
use au_contracts::platform::Files;
use au_contracts::widget::{Permission, WidgetOrigin};
use au_home::pack::{Folder, ImportedPack, PackError, export, export_with_files, inspect, unpack};
use au_testkit::{FakeFiles, FakeRuntime};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const DEST: &str = "/data/packs/first";

fn stored() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
}

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        writer.start_file(name, stored()).expect("start file");
        writer.write_all(data).expect("write file");
    }
    writer.finish().expect("finish archive").into_inner()
}

fn packed(bytes: &[u8], path: &str) -> Vec<u8> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).expect("archive");
    let mut data = Vec::new();
    zip.by_name(path).expect("entry").read_to_end(&mut data).expect("body");
    data
}

fn import(bytes: &[u8], grants: &[Permission], hosts: &[String]) -> ImportedPack {
    let files = FakeFiles::new();
    let rt = FakeRuntime::new();
    let result = rt
        .block_on(unpack(bytes, files.as_ref(), DEST, grants, hosts))
        .expect("import");
    let saved = rt
        .block_on(files.read(&format!("{DEST}/pack.json")))
        .expect("saved manifest");
    let manifest: Value = serde_json::from_slice(&saved).expect("manifest");
    assert_eq!(manifest["home"], json!(result.doc));
    assert!(files.paths().iter().all(|p| p.starts_with("/data/packs/first/")));
    result
}

fn lobby() -> HomeDoc {
    serde_json::from_value(json!({
        "name":"Morning", "id":"mine", "skin":{"id":"user.sun"},
        "scene":{"art":{"kind":"link","url":"https://sky.test/bg","fallback":"sun"},
            "reactions":[{"when":"tap","action":{"name":"playback.play","grants":null},
                "clip":{"kind":"link","url":"https://clip.test/a","fallback":"still"},
                "sound":{"kind":"link","url":"https://bell.test/b"}}]},
        "hero":{"art":{"kind":"link","url":"https://hero.test/h","fallback":"wave"},
            "reactions":[{"when":"double","action":"track.like"}]},
        "layouts":{"landscape":{"tiles":[{"id":"one","widget":"user.clock","rect":[1,2,20,10],
            "style":{"picture":{"kind":"link","url":"https://tile.test/p","fallback":"plain"}},
            "actions":{"tap":{"name":"queue.add","grants":["do:app"]},"double":"queue.play",
                "hold":"sound.sleep","scrollUp":"playback.next","scrollDown":"playback.previous"},
            "config":{"choice":"home.preset","caption":"playback.play"}}]},
            "portrait":{"tiles":[{"id":"two","widget":"dev.test.absent","rect":[0,0,20,12],
                "actions":{"tap":"lyrics.layer"}}]}}
    }))
    .expect("lobby")
}

fn widgets() -> BTreeMap<String, Folder> {
    let manifest = json!({
        "schema":1,"id":"user.clock","name":"Clock","version":"1.0.0","author":"Example","license":"MIT",
        "size":{"min":[6,5],"default":[10,10],"max":[50,50]},"uses":["playing","do:queue"],
        "settings":[{"key":"choice","label":"Choose","kind":"action","default":"queue.jump"},
            {"key":"caption","label":"Caption","kind":"text","default":""}],
        "view":{"kind":"picture","art":"https://widget.test/w"}
    });
    BTreeMap::from([(
        "user.clock".into(),
        Folder::from([("widget.json".into(), manifest.to_string().into_bytes())]),
    )])
}

fn untrusted() -> Vec<u8> {
    let mut home = json!(lobby());
    home["scene"]["reactions"][0]["action"]["grants"] = Value::Null;
    let manifest = json!({"schema":1,"name":"Morning","author":"Example","license":"MIT","home":home});
    archive(&[
        ("pack.json", manifest.to_string().as_bytes()),
        (
            "widgets/user.clock/widget.json",
            &widgets()["user.clock"]["widget.json"],
        ),
    ])
}

#[test]
fn export_import_is_equal() {
    let doc = HomeDoc {
        name: "Morning".into(),
        id: "first".into(),
        ..HomeDoc::default()
    };
    let bytes = export(&doc, None, &BTreeMap::new()).expect("export");
    assert_eq!(import(&bytes, &[], &[]).doc, doc);
    let id: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(inspect(&bytes).expect("review").id, id);
}

#[test]
fn review_lists_hosts_and_permissions() {
    let review = inspect(&untrusted()).expect("review");
    assert_eq!(
        review.art_hosts,
        [
            "bell.test",
            "clip.test",
            "hero.test",
            "sky.test",
            "tile.test",
            "widget.test"
        ]
    );
    assert_eq!(review.widgets[0].art_hosts, ["widget.test"]);
    assert_eq!(review.widgets[0].wants, [permission("playing"), permission("do:queue")]);
    assert!(review.widgets[0].info.grants.is_empty());
    let names: Vec<_> = review.actions.iter().map(|a| a.name.as_str()).collect();
    for name in [
        "playback.play",
        "track.like",
        "queue.add",
        "queue.play",
        "sound.sleep",
        "playback.next",
        "playback.previous",
        "home.preset",
        "lyrics.layer",
        "queue.jump",
    ] {
        assert!(names.contains(&name), "{name}");
    }
    assert_eq!(names.len(), 10);
    for area in ["app", "library", "playback", "queue", "sound"] {
        assert!(review.wants.contains(&permission(&format!("do:{area}"))));
    }
    assert_eq!(review.wants.len(), 5);
}

fn permission(text: &str) -> Permission {
    Permission::from(text.to_owned())
}

#[test]
fn imported_actions_are_marked() {
    for grants in [vec![permission("do:queue"), permission("do:library")], vec![]] {
        let imported = import(&untrusted(), &grants, &[]);
        let doc = &imported.doc;
        let tile = &doc.layouts.landscape.tiles[0];
        let actions = &tile.actions;
        for action in [
            &actions.tap,
            &actions.hold,
            &actions.double,
            &actions.scroll_up,
            &actions.scroll_down,
            &doc.scene.reactions[0].action,
            &doc.hero.as_ref().expect("hero").reactions[0].action,
            &doc.layouts.portrait.tiles[0].actions.tap,
        ] {
            assert_eq!(action.as_ref().expect("action").grants.as_ref(), Some(&grants));
        }
        assert_eq!(tile.config["choice"]["grants"], json!(grants));
        assert_eq!(tile.config["caption"], "playback.play");
        assert_eq!(imported.widgets[0].settings[0].default["grants"], json!(grants));
        let bytes = export(doc, None, &widgets()).expect("export");
        for name in ["pack.json", "widgets/user.clock/widget.json"] {
            assert!(
                !String::from_utf8(packed(&bytes, name))
                    .expect("text")
                    .contains("grants")
            );
        }
    }
}

#[test]
fn hosts_nobody_allowed_are_gone() {
    let files = FakeFiles::new();
    let rt = FakeRuntime::new();
    let imported = rt
        .block_on(unpack(&untrusted(), files.as_ref(), DEST, &[], &["hero.test".into()]))
        .expect("import");
    assert_eq!(imported.doc.scene.art, ArtRef::Builtin { id: "sun".into() });
    assert!(imported.doc.scene.reactions[0].sound.is_none());
    assert!(matches!(imported.doc.hero.expect("hero").art, ArtRef::Link { .. }));
    for path in files.paths() {
        let saved = String::from_utf8(rt.block_on(files.read(&path)).expect("read")).expect("text");
        for host in ["sky.test", "tile.test", "bell.test", "clip.test", "widget.test"] {
            assert!(!saved.contains(host), "{host} in {path}");
        }
    }
}

#[test]
fn own_widgets_and_skin_travel_along() {
    let skin = Skin {
        id: "user.sun".into(),
        ..Skin::default()
    };
    let folder = Folder::from([
        ("skin.json".into(), serde_json::to_vec(&skin).expect("skin")),
        ("fonts/new.ttf".into(), vec![7, 8]),
    ]);
    let bytes = export(&lobby(), Some(&folder), &widgets()).expect("export");
    let review = inspect(&bytes).expect("review");
    assert!(review.has_skin);
    assert!(
        review
            .warnings
            .iter()
            .any(|w| w.contains("two") && w.contains("dev.test.absent"))
    );
    let result = import(&bytes, &[permission("do:queue"), permission("storage")], &[]);
    assert_eq!(result.skin, Some(skin));
    assert_eq!(result.widgets[0].origin, WidgetOrigin::Installed);
    assert_eq!(result.widgets[0].grants, [permission("do:queue")]);
    assert_eq!(packed(&bytes, "skin/fonts/new.ttf"), [7, 8]);
}

#[test]
fn cached_art_is_never_packed() {
    let mut doc = lobby();
    let local = Folder::from([
        ("/private/pic.png".into(), vec![1, 2, 3]),
        ("/cache/art.png".into(), vec![4]),
    ]);
    let bytes = export_with_files(&doc, None, &widgets(), &local).expect("export links");
    assert_eq!(ZipArchive::new(Cursor::new(&bytes)).expect("zip").len(), 2);
    assert!(
        String::from_utf8(packed(&bytes, "pack.json"))
            .expect("json")
            .contains("https://sky.test/bg")
    );
    doc.scene.art = ArtRef::File {
        path: "/cache/art.png".into(),
    };
    let cached = export_with_files(&doc, None, &widgets(), &local).expect("refuse cached copy");
    assert_eq!(ZipArchive::new(Cursor::new(cached)).expect("zip").len(), 2);
    doc.scene.art = ArtRef::File {
        path: "/private/pic.png".into(),
    };
    let denied = export(&doc, None, &widgets()).expect("without local files");
    assert!(
        !String::from_utf8(packed(&denied, "pack.json"))
            .expect("json")
            .contains("/private")
    );
    assert_eq!(ZipArchive::new(Cursor::new(denied)).expect("zip").len(), 2);
    let allowed = export_with_files(&doc, None, &widgets(), &local).expect("local file confirmed");
    assert_eq!(ZipArchive::new(Cursor::new(&allowed)).expect("zip").len(), 3);
    let ArtRef::File { path } = import(&allowed, &[], &[]).doc.scene.art else {
        panic!("missing local file")
    };
    assert_eq!(
        packed(&allowed, path.strip_prefix("/data/packs/first/").expect("inside pack")),
        [1, 2, 3]
    );
}

#[test]
fn inspect_touches_nothing() {
    let bytes = untrusted();
    let first = inspect(&bytes).expect("in-memory review");
    assert_eq!(first, inspect(&bytes).expect("same bytes"));
    assert!(!first.art_hosts.is_empty());
    let files = FakeFiles::new();
    files.fill_up(true);
    assert!(
        FakeRuntime::new()
            .block_on(unpack(&bytes, files.as_ref(), DEST, &[], &[]))
            .is_err()
    );
    assert!(files.paths().is_empty());
}

fn reject(bytes: &[u8], reason: PackError) {
    assert_eq!(inspect(bytes).expect_err("rejected at review"), reason);
    let files = FakeFiles::new();
    let failed = FakeRuntime::new().block_on(unpack(bytes, files.as_ref(), DEST, &[], &[]));
    assert_eq!(failed.expect_err("rejected at import"), reason);
    assert!(files.paths().is_empty());
}

fn bomb() -> Vec<u8> {
    // Introduce a ZIP64 uncompressed size in the central directory of a one-byte entry.
    let mut bytes = archive(&[("x", b"x")]);
    let start = bytes.windows(4).position(|w| w == b"PK\x01\x02").expect("header");
    bytes[start + 24..start + 28].copy_from_slice(&u32::MAX.to_le_bytes());
    bytes[start + 30..start + 32].copy_from_slice(&12_u16.to_le_bytes());
    let mut extra = vec![1, 0, 8, 0];
    extra.extend((10_u64 << 30).to_le_bytes());
    bytes.splice(start + 47..start + 47, extra);
    let end = bytes.len() - 22;
    bytes[end + 12..end + 16].copy_from_slice(&59_u32.to_le_bytes());
    bytes
}

#[test]
fn hostile_zips() {
    for path in [
        "../x",
        "C:\\x",
        "/x",
        "media/../x",
        "skin/com1.png",
        "media/x:ads",
        "skin/x.",
    ] {
        reject(&archive(&[(path, b"bad")]), PackError::UnsafePath);
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer.add_symlink("pointer", "../x", stored()).expect("link");
    reject(&writer.finish().expect("zip").into_inner(), PackError::Symlink);
    for other in ["skin/ART", "skin/art/sub"] {
        reject(&archive(&[("skin/art", b"1"), (other, b"2")]), PackError::Duplicate);
    }
    let mut duplicate = archive(&[("skin/X", b"1"), ("skin/Y", b"2")]);
    for i in 0..=duplicate.len() - 6 {
        if &duplicate[i..i + 6] == b"skin/Y" {
            duplicate[i + 5] = b'X';
        }
    }
    reject(&duplicate, PackError::Duplicate);
    reject(&bomb(), PackError::TooLarge);
    let mut over = ZipWriter::new(Cursor::new(Vec::new()));
    for n in 0..501 {
        over.start_file(format!("media/{n}"), stored()).expect("entry");
    }
    reject(&over.finish().expect("zip").into_inner(), PackError::TooManyFiles);
    let mut many = ZipWriter::new(Cursor::new(Vec::new()));
    for n in 0..100_000 {
        many.start_file(format!("media/{n}"), stored()).expect("entry");
    }
    reject(&many.finish().expect("zip").into_inner(), PackError::TooManyFiles);
}

#[test]
fn rejects_builtin_ids_and_external_file_references() {
    let manifest = br#"{"schema":1,"name":"A","author":"","license":"","home":{}}"#;
    let skin = Skin {
        id: "aurestia.signal".into(),
        ..Skin::default()
    };
    reject(
        &archive(&[
            ("pack.json", manifest),
            ("skin/skin.json", &serde_json::to_vec(&skin).expect("skin")),
        ]),
        PackError::Builtin,
    );
    reject(
        &archive(&[
            ("pack.json", manifest),
            ("widgets/clock/widget.json", br#"{"id":"clock"}"#),
        ]),
        PackError::Builtin,
    );
    let bad = br#"{"schema":1,"name":"A","author":"","license":"","home":{"scene":{"art":{"kind":"file","path":"../other"}}}}"#;
    reject(&archive(&[("pack.json", bad)]), PackError::UnsafePath);
}

#[test]
fn import_never_merges_with_an_existing_folder() {
    let files = FakeFiles::new();
    let rt = FakeRuntime::new();
    let original = format!("{DEST}/pack.json");
    rt.block_on(files.write(&original, vec![11])).expect("original");
    let result = rt.block_on(unpack(&untrusted(), files.as_ref(), DEST, &[], &[]));
    assert_eq!(result.expect_err("occupied"), PackError::Occupied);
    assert_eq!(rt.block_on(files.read(&original)).expect("unchanged"), [11]);
    assert_eq!(files.paths(), [original]);
}

#[test]
fn fuzzed_inputs_leave_no_stray_files() {
    let original = untrusted();
    let mut seed = 0x5eed_0042_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as usize
    };
    let rt = FakeRuntime::new();
    for n in 0..500 {
        let mut bytes = original.clone();
        match n % 4 {
            0 => bytes.truncate(next() % original.len()),
            1 => bytes = (0..next() % 1024).map(|_| next() as u8).collect(),
            2 => {
                let invalid: Vec<_> = (0..next() % 256).map(|_| next() as u8).collect();
                bytes = archive(&[("pack.json", &invalid)]);
            }
            _ => {
                for _ in 0..1 + next() % 8 {
                    bytes[next() % original.len()] ^= 1 << (next() % 8);
                }
            }
        }
        let files = FakeFiles::new();
        let reviewed = inspect(&bytes);
        let result = rt.block_on(unpack(&bytes, files.as_ref(), DEST, &[], &[]));
        assert_eq!(result.is_ok(), reviewed.is_ok());
        if result.is_err() {
            assert!(files.paths().is_empty());
        } else {
            assert!(files.paths().iter().all(|p| p.starts_with("/data/packs/first/")));
        }
    }
}
