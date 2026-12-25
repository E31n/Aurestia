//! Widget manifests, hostile archives, installing, updating, removing and built-in packing.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::future::Future;
use std::io::{Cursor, Read as _, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use au_contracts::engine::FileInput;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::json::Problem;
use au_contracts::platform::{Dirs, Files};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_contracts::widget::{FieldKind, Permission, WidgetInfo, WidgetKind, WidgetOrigin, WidgetSource, WidgetState};
use au_net::http::{Net, NetConfig};
use au_testkit::{FakeFiles, FakeRuntime};
use au_widgets::builtin::builtin;
use au_widgets::install::{Installer, sha256_hex, storage_dir};
use au_widgets::manifest::{Manifest, Refresh, id_fits};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[path = "../src/builtin/pack.rs"]
mod pack;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x00";

fn dirs() -> Dirs {
    Dirs {
        data: "/data".into(),
        cache: "/cache".into(),
        logs: "/logs".into(),
    }
}

fn block<T>(future: impl Future<Output = T>) -> T {
    FakeRuntime::new().block_on(future)
}

struct Rig {
    files: Arc<FakeFiles>,
    dirs: Dirs,
    installer: Installer,
}

impl Rig {
    fn new() -> Self {
        let files = FakeFiles::new();
        let dirs = dirs();
        let files_port: Arc<dyn Files> = files.clone();
        let installer = Installer::new(files_port, &dirs, None);
        Self { files, dirs, installer }
    }
}

fn base_manifest(id: &str) -> Value {
    json!({
        "schema": 1,
        "id": id,
        "name": "Test widget",
        "version": "1.0.0",
        "author": "Example",
        "license": "MIT",
        "size": { "min": [6, 5], "default": [28, 22], "max": [80, 60] },
        "uses": ["library"],
        "settings": [
            { "key": "rows", "kind": "number", "label": "Rows", "default": 4, "min": 1, "max": 10 }
        ],
        "view": { "kind": "column", "children": [ { "kind": "text", "value": "hi" } ] }
    })
}

fn script_manifest() -> Value {
    let mut manifest = base_manifest("dev.example.script");
    let fields = manifest.as_object_mut().expect("manifest object");
    fields.remove("view");
    fields.insert("main".into(), json!("main.js"));
    fields.insert("refresh".into(), json!("state"));
    fields.insert("uses".into(), json!(["playing"]));
    manifest
}

fn manifest_text(manifest: &Value) -> String {
    serde_json::to_string(manifest).expect("manifest JSON")
}

fn problem_paths(problems: &[Problem]) -> Vec<String> {
    problems.iter().map(|problem| problem.path.clone()).collect()
}

fn zip_entries(entries: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file(name, options).expect("start zip entry");
        writer.write_all(&bytes).expect("write zip entry");
    }
    writer.finish().expect("finish zip").into_inner()
}

fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    zip_entries(
        entries
            .iter()
            .map(|(name, bytes)| ((*name).to_string(), bytes.to_vec()))
            .collect(),
    )
}

fn widget_zip(manifest: &Value) -> Vec<u8> {
    let text = manifest_text(manifest);
    zip_bytes(&[("widget.json", text.as_bytes())])
}

fn install_zip(rig: &mut Rig, manifest: &Value) -> WidgetInfo {
    let bytes = widget_zip(manifest);
    let review = block(rig.installer.review(WidgetSource::Zip(FileInput::Bytes(bytes)))).expect("review");
    let grants = review.wants.clone();
    let id = review.id.clone();
    block(rig.installer.install(&id, &grants)).expect("install")
}

fn reject_zip(rig: &mut Rig, bytes: Vec<u8>) -> CoreError {
    block(rig.installer.review(WidgetSource::Zip(FileInput::Bytes(bytes)))).expect_err("hostile archive accepted")
}

fn message_has(error: &CoreError, needle: &str) {
    assert!(
        error.message.contains(needle),
        "expected `{needle}` in error message `{}`",
        error.message
    );
}

#[test]
fn sha256_matches_known_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn problems_are_listed_all_at_once() {
    let value = json!({
        "schema": 0,
        "id": "Bad Id",
        "name": "",
        "version": "v1",
        "author": "",
        "license": "",
        "size": { "min": [40, 10], "default": [20, 22], "max": [80, 5] },
        "uses": ["playing", "net:localhost", "do:everything"],
        "settings": [
            { "key": "rows", "kind": "number", "label": "Rows", "min": 10, "max": 1, "default": 50 },
            { "key": "rows", "kind": "toggle", "label": "Again", "default": "yes" }
        ],
        "emblem": { "layers": [
            { "path": "", "beats": 0.1, "dash": [0.0], "color": "not a colour", "motion": "wobble" }
        ] },
        "view": { "kind": "text" },
        "views": []
    });
    let problems = Manifest::parse_value(&value).expect_err("the manifest has many problems");
    let paths = problem_paths(&problems);
    for expected in [
        "schema",
        "id",
        "name",
        "version",
        "author",
        "license",
        "size",
        "uses[1]",
        "uses[2]",
        "settings[0].max",
        "settings[0].default",
        "settings[1].key",
        "settings[1].default",
        "emblem.layers[0].path",
        "emblem.layers[0].color",
        "emblem.layers[0].motion",
        "emblem.layers[0].beats",
        "emblem.layers[0].dash",
        "view",
        "views",
    ] {
        assert!(
            paths.contains(&expected.to_string()),
            "missing `{expected}` in {paths:?}"
        );
    }
    assert!(problems.iter().all(|problem| !problem.message.is_empty()));
    let broken = Manifest::parse("not json").expect_err("invalid JSON");
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0].path, "");
}

#[test]
fn blocks_or_script() {
    let mut empty = base_manifest("dev.example.forms");
    empty.as_object_mut().expect("object").remove("view");
    let problems = Manifest::parse_value(&empty).expect_err("no form");
    assert!(problem_paths(&problems).contains(&String::new()));

    let mut two = base_manifest("dev.example.forms");
    two["views"] = json!([{ "view": { "kind": "space" } }]);
    let problems = Manifest::parse_value(&two).expect_err("view and views");
    let paths = problem_paths(&problems);
    assert!(paths.contains(&"view".to_string()));
    assert!(paths.contains(&"views".to_string()));

    let mut view_and_main = base_manifest("dev.example.forms");
    view_and_main["main"] = json!("main.js");
    let problems = Manifest::parse_value(&view_and_main).expect_err("view and main");
    let paths = problem_paths(&problems);
    assert!(paths.contains(&"view".to_string()));
    assert!(paths.contains(&"main".to_string()));

    let parsed = Manifest::parse_value(&base_manifest("dev.example.forms")).expect("view");
    assert_eq!(parsed.kind, WidgetKind::Blocks);
    assert!(parsed.view.is_some());
    assert!(parsed.main.is_none());

    let mut versions = base_manifest("dev.example.forms");
    let raw_views = json!([{ "from": [40, 20], "view": { "kind": "space" } }, { "view": { "kind": "space" } }]);
    versions["views"] = raw_views.clone();
    versions.as_object_mut().expect("object").remove("view");
    let parsed = Manifest::parse_value(&versions).expect("views");
    assert_eq!(parsed.kind, WidgetKind::Blocks);
    assert_eq!(parsed.views, Some(raw_views));
    assert!(parsed.view.is_none());

    let mut script = script_manifest();
    script["refresh"] = json!("second");
    script["uses"] = json!(["playing", "net:api.example.com"]);
    let parsed = Manifest::parse_value(&script).expect("script");
    assert_eq!(parsed.kind, WidgetKind::Script);
    assert_eq!(parsed.refresh, Refresh::Second);
    assert_eq!(parsed.main.as_deref(), Some("main.js"));
    assert!(parsed.view.is_none());

    let mut bad_main = script_manifest();
    bad_main["main"] = json!("../main.js");
    let problems = Manifest::parse_value(&bad_main).expect_err("main outside the folder");
    assert!(problem_paths(&problems).contains(&"main".to_string()));

    let mut bad_refresh = script_manifest();
    bad_refresh["refresh"] = json!("often");
    let problems = Manifest::parse_value(&bad_refresh).expect_err("bad refresh");
    assert!(problem_paths(&problems).contains(&"refresh".to_string()));
}

fn emblem_manifest(layers: Value) -> Value {
    let mut manifest = base_manifest("dev.example.emblem");
    manifest["emblem"] = json!({ "layers": layers });
    manifest
}

#[test]
fn emblem_is_checked() {
    let layer = json!({
        "path": "M0 0L10 10Z",
        "color": "accent",
        "line": 2.0,
        "dash": [1.0, 2.0],
        "opacity": 0.5,
        "motion": "spin",
        "beats": 2.0,
        "by": 90.0,
        "pivot": [50, 50]
    });
    let manifest = Manifest::parse_value(&emblem_manifest(json!([layer.clone()]))).expect("valid emblem");
    let emblem = manifest.emblem.expect("emblem");
    assert_eq!(emblem.layers.len(), 1);
    assert_eq!(emblem.layers[0].path, "M0 0L10 10Z");

    let many = Value::Array(
        (0..17)
            .map(|_| json!({ "path": "M0 0L1 1Z", "motion": "still" }))
            .collect(),
    );
    let problems = Manifest::parse_value(&emblem_manifest(many)).expect_err("too many layers");
    assert!(problem_paths(&problems).contains(&"emblem.layers".to_string()));

    let mut too_long = layer.clone();
    too_long["path"] = json!("M".repeat(4097));
    let problems = Manifest::parse_value(&emblem_manifest(json!([too_long]))).expect_err("long path");
    assert!(problem_paths(&problems).contains(&"emblem.layers[0].path".to_string()));

    for (key, value, path) in [
        ("beats", json!(0.1), "emblem.layers[0].beats"),
        ("beats", json!(65.0), "emblem.layers[0].beats"),
        ("dash", json!([1, 1, 1, 1, 1, 1, 1, 1, 1]), "emblem.layers[0].dash"),
        ("dash", json!([1.0, 0.0]), "emblem.layers[0].dash"),
        ("color", json!("nope"), "emblem.layers[0].color"),
        ("motion", json!("wobble"), "emblem.layers[0].motion"),
        ("opacity", json!(1.5), "emblem.layers[0].opacity"),
        ("phase", json!(1), "emblem.layers[0].phase"),
    ] {
        let mut bad = layer.clone();
        bad[key] = value;
        let problems = Manifest::parse_value(&emblem_manifest(json!([bad]))).expect_err(key);
        assert!(
            problem_paths(&problems).contains(&path.to_string()),
            "{key}: {:?}",
            problem_paths(&problems)
        );
    }
}

fn settings_error(settings: Value) -> Vec<String> {
    let mut manifest = base_manifest("dev.example.settings");
    manifest["settings"] = settings;
    let problems = Manifest::parse_value(&manifest).expect_err("invalid settings");
    problem_paths(&problems)
}

#[test]
fn settings_are_checked() {
    let mut manifest = base_manifest("dev.example.settings");
    manifest["settings"] = json!([
        { "key": "text", "kind": "text", "label": "Text", "max": 5, "default": "abc" },
        { "key": "number", "kind": "number", "label": "Number", "min": 1, "max": 10, "step": 0.5, "default": 4.5 },
        { "key": "toggle", "kind": "toggle", "label": "Toggle", "default": true },
        { "key": "choice", "kind": "choice", "label": "Choice", "options": ["a", "b"], "default": "b" },
        { "key": "color", "kind": "color", "label": "Color", "default": "#E9B44C" },
        { "key": "icon", "kind": "icon", "label": "Icon", "default": "play" },
        { "key": "picture", "kind": "picture", "label": "Picture", "default": "bg.png" },
        { "key": "font", "kind": "font", "label": "Font", "default": "UI" },
        { "key": "playlist", "kind": "playlist", "label": "Playlist", "default": "Mix" },
        { "key": "album", "kind": "album", "label": "Album", "default": 7 },
        { "key": "artist", "kind": "artist", "label": "Artist", "default": "Nova Kei" },
        { "key": "source", "kind": "source", "label": "Source", "default": 3 },
        { "key": "mix", "kind": "mix", "label": "Mix", "default": "daily" },
        { "key": "page", "kind": "page", "label": "Page", "default": "player" },
        { "key": "action", "kind": "action", "label": "Action", "default": "playback.toggle" }
    ]);
    let parsed = Manifest::parse_value(&manifest).expect("every field kind");
    let kinds: Vec<&str> = parsed
        .settings
        .iter()
        .map(|field| match &field.kind {
            FieldKind::Text { .. } => "text",
            FieldKind::Number { .. } => "number",
            FieldKind::Toggle => "toggle",
            FieldKind::Choice { .. } => "choice",
            FieldKind::Color => "color",
            FieldKind::Icon => "icon",
            FieldKind::Picture => "picture",
            FieldKind::Font => "font",
            FieldKind::Playlist => "playlist",
            FieldKind::Album => "album",
            FieldKind::Artist => "artist",
            FieldKind::Source => "source",
            FieldKind::Mix => "mix",
            FieldKind::Page => "page",
            FieldKind::Action => "action",
            _ => "unknown",
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "text", "number", "toggle", "choice", "color", "icon", "picture", "font", "playlist", "album", "artist",
            "source", "mix", "page", "action"
        ]
    );

    let mut defaulted = base_manifest("dev.example.defaults");
    defaulted["settings"] = json!([
        { "key": "a", "kind": "toggle", "label": "A" },
        { "key": "b", "kind": "number", "label": "B", "min": 2, "max": 9 },
        { "key": "c", "kind": "text", "label": "C" },
        { "key": "d", "kind": "choice", "label": "D", "options": ["x", "y"] }
    ]);
    let parsed = Manifest::parse_value(&defaulted).expect("defaults fill in");
    assert_eq!(parsed.settings[0].default, json!(false));
    assert_eq!(parsed.settings[1].default.as_f64(), Some(2.0));
    assert_eq!(parsed.settings[2].default, json!(""));
    assert_eq!(parsed.settings[3].default, json!("x"));

    for (settings, path) in [
        (
            json!([{ "key": "rows", "kind": "number", "label": "Rows", "min": 1, "max": 10, "default": 50 }]),
            "settings[0].default",
        ),
        (
            json!([{ "key": "rows", "kind": "text", "label": "Rows", "max": 3, "default": "abcd" }]),
            "settings[0].default",
        ),
        (
            json!([{ "key": "rows", "kind": "toggle", "label": "Rows", "default": "yes" }]),
            "settings[0].default",
        ),
        (
            json!([{ "key": "rows", "kind": "choice", "label": "Rows", "options": ["a", "b"], "default": "c" }]),
            "settings[0].default",
        ),
        (
            json!([{ "key": "rows", "kind": "color", "label": "Rows", "default": "nope" }]),
            "settings[0].default",
        ),
        (
            json!([
                { "key": "rows", "kind": "toggle", "label": "One" },
                { "key": "rows", "kind": "toggle", "label": "Two" }
            ]),
            "settings[1].key",
        ),
        (
            json!([{ "key": "rows", "kind": "choice", "label": "Rows", "options": [] }]),
            "settings[0].options",
        ),
        (
            json!([{ "key": "rows", "kind": "number", "label": "Rows", "min": 10, "max": 1 }]),
            "settings[0].max",
        ),
        (
            json!([{ "key": "rows", "kind": "number", "label": "Rows", "step": 0 }]),
            "settings[0].step",
        ),
        (
            json!([{ "key": "rows", "kind": "magic", "label": "Rows" }]),
            "settings[0].kind",
        ),
        (
            json!([{ "key": "Two Parts", "kind": "toggle", "label": "Rows" }]),
            "settings[0].key",
        ),
        (json!([{ "key": "rows", "kind": "toggle" }]), "settings[0].label"),
    ] {
        let paths = settings_error(settings);
        assert!(paths.contains(&path.to_string()), "missing `{path}` in {paths:?}");
    }
}

#[test]
fn permissions_are_exact() {
    let mut manifest = script_manifest();
    manifest["uses"] = json!([
        "playing",
        "queue",
        "lyrics",
        "library",
        "stats",
        "sources",
        "downloads",
        "sound",
        "do:playback",
        "do:queue",
        "do:library",
        "do:sound",
        "do:app",
        "storage",
        "net:api.example.com",
        "net:API.Example.com",
        "net:example.com",
        "net:93.184.216.34"
    ]);
    let parsed = Manifest::parse_value(&manifest).expect("valid permissions");
    assert!(
        parsed
            .uses
            .contains(&Permission::from("net:api.example.com".to_string()))
    );
    assert!(parsed.uses.contains(&Permission::from("do:queue".to_string())));

    for bad in [
        "net:*",
        "net:127.0.0.1",
        "net:localhost",
        "net:10.0.0.5",
        "net:192.168.1.4",
        "net:172.16.0.1",
        "net:169.254.1.1",
        "net:100.64.0.1",
        "net:api.example.com:443",
        "net:",
        "net:example.com/path",
        "net:user@example.com",
        "net:.example.com",
        "net:example.com.",
        "net:api..example.com",
        "net:example",
        "net:foo.local",
        "net:foo.internal",
        "net:foo.home.arpa",
        "net:fe80::1",
        "do:everything",
        "do:",
        "storage:1",
        "unknown",
        "system",
        "theme",
    ] {
        let mut manifest = script_manifest();
        manifest["uses"] = json!([bad]);
        let problems = Manifest::parse_value(&manifest).expect_err(bad);
        assert!(
            problem_paths(&problems).contains(&"uses[0]".to_string()),
            "{bad}: {:?}",
            problem_paths(&problems)
        );
    }

    let mut block_widget = base_manifest("dev.example.block");
    block_widget["uses"] = json!(["net:api.example.com"]);
    let problems = Manifest::parse_value(&block_widget).expect_err("a block widget cannot use the network");
    assert!(problem_paths(&problems).contains(&"uses[0]".to_string()));
}

#[test]
fn ids() {
    for id in [
        "now-playing",
        "user.now-playing",
        "dev.example.playlist-peek",
        "example.widget",
    ] {
        let parsed = Manifest::parse_value(&base_manifest(id)).expect(id);
        assert_eq!(parsed.id, id);
    }
    for bad in [
        "Now-Playing",
        "now..playing",
        "-now",
        "now-",
        "user.",
        "dev..example.x",
        "a/b",
        "",
    ] {
        let problems = Manifest::parse_value(&base_manifest(bad)).expect_err(bad);
        assert!(
            problem_paths(&problems).contains(&"id".to_string()),
            "{bad}: {:?}",
            problem_paths(&problems)
        );
    }
    let long = "a".repeat(65);
    let problems = Manifest::parse_value(&base_manifest(&long)).expect_err("long id");
    assert!(problem_paths(&problems).contains(&"id".to_string()));

    assert!(id_fits(WidgetOrigin::Builtin, "now-playing"));
    assert!(!id_fits(WidgetOrigin::Builtin, "dev.example.x"));
    assert!(!id_fits(WidgetOrigin::Builtin, "user.x"));
    assert!(id_fits(WidgetOrigin::Own, "user.x"));
    assert!(!id_fits(WidgetOrigin::Own, "now-playing"));
    assert!(!id_fits(WidgetOrigin::Own, "dev.example.x"));
    assert!(id_fits(WidgetOrigin::Installed, "dev.example.x"));
    assert!(!id_fits(WidgetOrigin::Installed, "now-playing"));
    assert!(!id_fits(WidgetOrigin::Installed, "user.x"));

    let mut rig = Rig::new();
    let builtin_id = widget_zip(&base_manifest("now-playing"));
    let error = block(rig.installer.review(WidgetSource::Zip(FileInput::Bytes(builtin_id))))
        .expect_err("an installed widget may not take a built-in id");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    let own_id = widget_zip(&base_manifest("user.mine"));
    let error = block(rig.installer.review(WidgetSource::Zip(FileInput::Bytes(own_id))))
        .expect_err("an installed widget may not take an own id");
    assert_eq!(error.code, ErrorCode::InvalidInput);

    let installed = install_zip(&mut rig, &base_manifest("dev.example.mine"));
    assert_eq!(installed.id.0, "dev.example.mine");

    let error = block(rig.installer.save_own(None, base_manifest("dev.example.own")))
        .expect_err("an own widget id starts with user.");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    let error = block(
        rig.installer
            .save_own(Some("dev.example.explicit"), base_manifest("user.mine")),
    )
    .expect_err("an explicit own id must start with user.");
    assert_eq!(error.code, ErrorCode::InvalidInput);

    let own = block(rig.installer.save_own(None, base_manifest("user.own"))).expect("own widget");
    assert_eq!(own.id.0, "user.own");
    assert_eq!(own.origin, WidgetOrigin::Own);
    let copy = block(rig.installer.save_own(None, base_manifest("now-playing"))).expect("copy of a built-in");
    assert_eq!(copy.id.0, "user.now-playing");
}

#[test]
fn hostile_archives() {
    let mut rig = Rig::new();
    let text = manifest_text(&base_manifest("dev.example.hostile"));
    let manifest = text.as_bytes();

    let error = reject_zip(&mut rig, zip_bytes(&[("widget.json", manifest), ("../evil.png", PNG)]));
    message_has(&error, "..");
    let error = reject_zip(&mut rig, zip_bytes(&[("widget.json", manifest), ("C:/evil.png", PNG)]));
    message_has(&error, "drive");
    let error = reject_zip(&mut rig, zip_bytes(&[("widget.json", manifest), ("pic\\x.png", PNG)]));
    message_has(&error, "backslash");
    let error = reject_zip(
        &mut rig,
        zip_bytes(&[("widget.json", manifest), ("/etc/evil.png", PNG)]),
    );
    message_has(&error, "absolute");
    let error = reject_zip(&mut rig, zip_bytes(&[("widget.json", manifest), ("CON.png", PNG)]));
    message_has(&error, "device");
    let error = reject_zip(
        &mut rig,
        zip_bytes(&[("widget.json", manifest), ("pic.png", PNG), ("PIC.PNG", PNG)]),
    );
    message_has(&error, "same name");

    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("widget.json", SimpleFileOptions::default())
        .expect("start manifest");
    writer.write_all(manifest).expect("write manifest");
    writer
        .add_symlink("link", "/etc/passwd", SimpleFileOptions::default())
        .expect("add symlink");
    let symlink = writer.finish().expect("finish zip").into_inner();
    let error = reject_zip(&mut rig, symlink);
    message_has(&error, "link");

    let mut big = PNG.to_vec();
    big.resize(2_200_000, 0);
    let error = reject_zip(
        &mut rig,
        zip_entries(vec![("widget.json".into(), manifest.to_vec()), ("big.png".into(), big)]),
    );
    message_has(&error, "2 MB");

    let mut many_files = vec![("widget.json".to_string(), manifest.to_vec())];
    for index in 0..64 {
        many_files.push((format!("p{index}.png"), PNG.to_vec()));
    }
    let error = reject_zip(&mut rig, zip_entries(many_files));
    message_has(&error, "64");

    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("widget.json", SimpleFileOptions::default())
        .expect("start manifest");
    writer.write_all(manifest).expect("write manifest");
    for index in 0..100_000 {
        writer
            .add_directory(format!("d{index}"), SimpleFileOptions::default())
            .expect("add directory");
    }
    let entries = writer.finish().expect("finish zip").into_inner();
    let error = reject_zip(&mut rig, entries);
    message_has(&error, "too many entries");

    let error = reject_zip(
        &mut rig,
        zip_bytes(&[("widget.json", manifest), ("pic.png", b"\xff\xd8\xff\xe0")]),
    );
    message_has(&error, "not a PNG");
    let error = reject_zip(
        &mut rig,
        zip_bytes(&[("widget.json", manifest), ("anim.gif", b"GIF89a")]),
    );
    message_has(&error, "PNG, JPEG or WebP");
    let error = reject_zip(
        &mut rig,
        zip_bytes(&[("widget.json", manifest), ("notes.txt", b"hello")]),
    );
    message_has(&error, "unsupported file");
    let error = reject_zip(&mut rig, zip_bytes(&[("pic.png", PNG)]));
    message_has(&error, "widget.json");
    let error = reject_zip(&mut rig, zip_bytes(&[("widget.json", b"{}")]));
    message_has(&error, "manifest");

    assert!(
        rig.files.paths().is_empty(),
        "nothing is written before a review is installed: {:?}",
        rig.files.paths()
    );
}

#[test]
fn update_with_more_permissions_waits() {
    let mut rig = Rig::new();
    let mut first = base_manifest("dev.example.update");
    first["name"] = json!("First");
    let installed = install_zip(&mut rig, &first);
    assert_eq!(installed.version, "1.0.0");
    assert_eq!(installed.state, WidgetState::Ready);
    let library = Permission::from("library".to_string());
    let queue = Permission::from("do:queue".to_string());

    let mut second = base_manifest("dev.example.update");
    second["name"] = json!("Second");
    second["version"] = json!("1.0.1");
    second["uses"] = json!(["library", "do:queue"]);
    let bytes = widget_zip(&second);
    let review = block(rig.installer.review(WidgetSource::Zip(FileInput::Bytes(bytes)))).expect("review update");
    assert_eq!(review.info.version, "1.0.1");
    assert_eq!(review.info.grants, vec![library.clone()]);
    assert_eq!(review.added_since_last, vec![queue.clone()]);

    let waited =
        block(rig.installer.update(&review.id, std::slice::from_ref(&library))).expect("waiting is not an error");
    assert_eq!(waited.version, "1.0.0");
    let listed = block(rig.installer.list()).expect("list");
    let listed = listed
        .iter()
        .find(|widget| widget.id.0 == "dev.example.update")
        .expect("listed");
    assert_eq!(listed.version, "1.0.0");
    assert_eq!(listed.name, "First");
    let stored = block(rig.files.read("/data/widgets/dev.example.update/1.0.0/widget.json")).expect("old version");
    let stored: Value = serde_json::from_slice(&stored).expect("old manifest JSON");
    assert_eq!(stored["name"], json!("First"));

    let updated = block(rig.installer.update(&review.id, &[library.clone(), queue.clone()])).expect("approved update");
    assert_eq!(updated.version, "1.0.1");
    assert_eq!(updated.name, "Second");
    assert_eq!(updated.grants, vec![library, queue]);
    let listed = block(rig.installer.list()).expect("list");
    let listed = listed
        .iter()
        .find(|widget| widget.id.0 == "dev.example.update")
        .expect("listed");
    assert_eq!(listed.version, "1.0.1");
    assert_eq!(listed.grants.len(), 2);
    assert!(rig.files.paths().iter().all(|path| !path.contains("1.0.0")));
}

struct TokioRt {
    start: Instant,
}

impl TokioRt {
    fn new() -> Self {
        Self { start: Instant::now() }
    }
}

impl Runtime for TokioRt {
    fn spawn(&self, _name: &'static str, task: BoxFut<'static, ()>) -> TaskHandle {
        let handle = tokio::spawn(task).abort_handle();
        TaskHandle::new(move || handle.abort())
    }

    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()> {
        Box::pin(tokio::time::sleep(Duration::from_millis(ms)))
    }

    fn unix_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or(0)
    }

    fn mono_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

struct ChangingServer {
    address: String,
    requests: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl ChangingServer {
    fn start(responses: Vec<Vec<u8>>) -> Self {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind test server");
        listener.set_nonblocking(true).expect("nonblocking listener");
        let address = listener.local_addr().expect("server address").to_string();
        let requests = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let seen = requests.clone();
        let flag = stop.clone();
        let handle = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // On Windows it would inherit this from the listener.
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                        let mut buffer = [0u8; 2048];
                        let _ = stream.read(&mut buffer);
                        let count = seen.fetch_add(1, Ordering::Relaxed);
                        let body = &responses[count.min(responses.len().saturating_sub(1))];
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            address,
            requests,
            stop,
            handle: Some(handle),
        }
    }

    fn url(&self) -> String {
        format!("http://{}/widget.zip", self.address)
    }

    fn requests(&self) -> usize {
        self.requests.load(Ordering::Relaxed)
    }
}

impl Drop for ChangingServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[tokio::test]
async fn installs_what_was_reviewed() {
    let mut first = base_manifest("dev.example.web");
    first["name"] = json!("First");
    let mut second = base_manifest("dev.example.web");
    second["name"] = json!("Second");
    second["version"] = json!("2.0.0");
    let first_bytes = widget_zip(&first);
    let second_bytes = widget_zip(&second);
    let server = ChangingServer::start(vec![first_bytes.clone(), second_bytes.clone()]);

    let files = FakeFiles::new();
    let dirs = dirs();
    let files_port: Arc<dyn Files> = files.clone();
    let runtime: Arc<dyn Runtime> = Arc::new(TokioRt::new());
    let net = Net::new(NetConfig::new(), runtime);
    let mut installer = Installer::new(files_port, &dirs, Some(net));

    let review = installer
        .review(WidgetSource::Url(server.url()))
        .await
        .expect("review from address");
    assert_eq!(review.id, sha256_hex(&first_bytes));
    assert_eq!(review.info.name, "First");
    let grants = review.wants.clone();
    let installed = installer.install(&review.id, &grants).await.expect("install");
    assert_eq!(installed.name, "First");
    assert_eq!(server.requests(), 1, "install never fetches the address again");
    let stored = files
        .read("/data/widgets/dev.example.web/1.0.0/widget.json")
        .await
        .expect("stored manifest");
    let stored: Value = serde_json::from_slice(&stored).expect("stored JSON");
    assert_eq!(stored["name"], json!("First"));

    let again = installer
        .review(WidgetSource::Url(server.url()))
        .await
        .expect("review changed answer");
    assert_eq!(again.id, sha256_hex(&second_bytes));
    assert_eq!(again.info.name, "Second");
    let refused = installer
        .install(&review.id, &grants)
        .await
        .expect_err("an id that is not the last review is refused");
    assert_eq!(refused.code, ErrorCode::InvalidInput);
    let installed = installer
        .install(&again.id, &again.wants)
        .await
        .expect("install second");
    assert_eq!(installed.name, "Second");
    assert_eq!(
        server.requests(),
        2,
        "installing the second review does not fetch again"
    );
}

#[test]
fn folder_loads_in_place() {
    let mut rig = Rig::new();
    let root = "/data/dev/my-widget";
    let text = manifest_text(&base_manifest("dev.example.folder"));
    block(rig.files.write(&format!("{root}/widget.json"), text.into_bytes())).expect("write manifest");
    block(rig.files.write(&format!("{root}/icon.png"), PNG.to_vec())).expect("write picture");
    let review = block(rig.installer.review(WidgetSource::Folder(root.to_string()))).expect("folder review");
    assert_eq!(review.info.id.0, "dev.example.folder");
    assert_eq!(review.id.len(), 64);
    let info = block(rig.installer.install(&review.id, &review.wants)).expect("install folder");
    assert_eq!(info.origin, WidgetOrigin::Installed);
    let copied = block(rig.files.read("/data/widgets/dev.example.folder/1.0.0/icon.png")).expect("copied picture");
    assert_eq!(copied, PNG);
}

#[test]
fn remove_deletes_its_data() {
    let mut rig = Rig::new();
    install_zip(&mut rig, &base_manifest("dev.example.gone"));
    let data_path = format!("{}/recent", storage_dir(&rig.dirs, "dev.example.gone"));
    block(rig.files.write(&data_path, b"saved".to_vec())).expect("write widget data");
    assert!(rig.files.paths().iter().any(|path| path == &data_path));

    block(rig.installer.remove("dev.example.gone")).expect("remove");
    let listed = block(rig.installer.list()).expect("list");
    assert!(listed.iter().all(|widget| widget.id.0 != "dev.example.gone"));
    assert!(
        rig.files.paths().iter().all(|path| !path.contains("dev.example.gone")),
        "files and data stay: {:?}",
        rig.files.paths()
    );
}

#[test]
fn id_belongs_to_first_author() {
    let mut rig = Rig::new();
    let mut first = base_manifest("dev.example.owner");
    first["author"] = json!("Alice");
    install_zip(&mut rig, &first);

    let mut second = base_manifest("dev.example.owner");
    second["author"] = json!("Bob");
    second["version"] = json!("2.0.0");
    let bytes = widget_zip(&second);
    let error = block(rig.installer.review(WidgetSource::Zip(FileInput::Bytes(bytes))))
        .expect_err("another author cannot take the id");
    assert_eq!(error.code, ErrorCode::Conflict);
    let listed = block(rig.installer.list()).expect("list");
    let listed = listed
        .iter()
        .find(|widget| widget.id.0 == "dev.example.owner")
        .expect("listed");
    assert_eq!(listed.author, "Alice");
}

#[test]
fn saving_is_all_or_nothing() {
    let mut rig = Rig::new();
    let mut manifest = base_manifest("user.mine");
    manifest["name"] = json!("Old version");
    let saved = block(rig.installer.save_own(None, manifest.clone())).expect("save first");
    assert_eq!(saved.name, "Old version");
    let path = "/data/widgets/user.mine/1.0.0/widget.json";
    let before = block(rig.files.read(path)).expect("old file");

    manifest["name"] = json!("New version");
    rig.files.fill_up(true);
    let failed = block(rig.installer.save_own(None, manifest.clone())).expect_err("storage is full");
    assert_eq!(failed.code, ErrorCode::StorageFull);
    rig.files.fill_up(false);

    let listed = block(rig.installer.list()).expect("list after crash");
    let listed = listed.iter().find(|widget| widget.id.0 == "user.mine").expect("listed");
    assert_eq!(listed.name, "Old version");
    assert_eq!(listed.origin, WidgetOrigin::Own);
    let after = block(rig.files.read(path)).expect("old file after crash");
    assert_eq!(after, before);

    let saved = block(rig.installer.save_own(None, manifest)).expect("save second");
    assert_eq!(saved.name, "New version");
    let listed = block(rig.installer.list()).expect("list after save");
    let listed = listed.iter().find(|widget| widget.id.0 == "user.mine").expect("listed");
    assert_eq!(listed.name, "New version");
}

#[test]
fn new_folder_is_a_new_builtin() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/widgets");
    let on_disk = pack::scan(&root).expect("scan assets/widgets");
    let ids: Vec<&str> = builtin().iter().map(|item| item.id).collect();
    let expected: Vec<&str> = on_disk.iter().map(|widget| widget.id.as_str()).collect();
    assert_eq!(ids, expected, "builtin() has every folder of assets/widgets");
    for item in builtin() {
        assert!(item.file("widget.json").is_some(), "{} has widget.json", item.id);
    }

    let temp = tempfile::tempdir().expect("temp dir");
    let assets = temp.path().join("widgets");
    std::fs::create_dir_all(assets.join("first")).expect("first folder");
    std::fs::write(assets.join("first/widget.json"), "{}").expect("first manifest");
    let before = pack::scan(&assets).expect("scan before");
    assert_eq!(
        before.iter().map(|widget| widget.id.as_str()).collect::<Vec<_>>(),
        vec!["first"]
    );

    std::fs::create_dir_all(assets.join("second")).expect("second folder");
    std::fs::write(assets.join("second/widget.json"), "{}").expect("second manifest");
    let after = pack::scan(&assets).expect("scan after");
    assert_eq!(
        after.iter().map(|widget| widget.id.as_str()).collect::<Vec<_>>(),
        vec!["first", "second"]
    );
    let rendered = pack::render(&after, "assets/widgets");
    assert!(rendered.contains("\"second\""), "the new folder is packed");
    assert!(rendered.contains("assets/widgets/second/widget.json"));
}
