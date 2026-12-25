//! The lobby and builder through the public engine boundary.
#![cfg(test)]

use std::sync::Arc;

use au_contracts::engine::{
    Bookmark, EngineApi, FileInput, HomeIntent, Intent, Query, QueryResult, StatsReport, UiRequest, WidgetIntent,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{Action, EditOp, HomeDoc, LayoutKind, SoundRef, Tile};
use au_contracts::ids::{BookmarkId, TrackId, WidgetId};
use au_contracts::platform::Files;
use au_contracts::rt::BoxFut;
use au_contracts::widget::{Block, Permission, TextValue, WidgetOrigin, WidgetSource};
use au_engine::spine::{EngineCx, Filled, Modules, Part};
use au_engine::{Engine, EngineBuilder};
use au_home::pack;
use au_net::http::{BodyStream, Net, NetConfig, Transport, TransportRequest};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::media::{ArtCacheEntry, MediaRepo};
use au_testkit::{AudioCall, FakeAudio, FakeFiles, FakePlatform, FakeRuntime, START, audio_files};
use au_widgets::install::sha256_hex;
use serde_json::{Value, json};

struct Offline;

impl Transport for Offline {
    fn execute(&self, _: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::Offline, "offline fixture")) })
    }
}

struct Kit {
    rt: Arc<FakeRuntime>,
    files: Arc<FakeFiles>,
    audio: Arc<FakeAudio>,
    db: Db,
    engine: Engine,
}

fn manifest(id: &str, text: &str) -> Value {
    json!({
        "schema":1, "id":id, "name":"Example", "version":"1.0.0", "author":"Test", "license":"MIT",
        "size":{"min":[3,3],"default":[14,10],"max":[40,40]}, "uses":["do:app"],
        "view":{"kind":"text","value":text,"press":"app.open"}
    })
}

fn tile(id: &str) -> Tile {
    serde_json::from_value(json!({"id": id, "widget":"user.test", "rect":[0,0,20,10]})).unwrap()
}

impl Kit {
    fn new() -> Self {
        Self::with(Filled, 0)
    }

    fn with(modules: impl Modules, elapsed: u64) -> Self {
        let rt = FakeRuntime::new();
        rt.advance_ms(elapsed);
        let db = rt
            .block_on(Db::open(
                DbConfig {
                    location: DbLocation::Memory,
                    readers: 1,
                },
                rt.clone(),
            ))
            .unwrap();
        let files = FakeFiles::new();
        let audio = FakeAudio::new(rt.clone());
        let engine = EngineBuilder {
            rt: rt.clone(),
            files: files.clone(),
            audio: audio.clone(),
            platform: FakePlatform::new(),
            db: Some(db.clone()),
            net: Some(Net::new(
                NetConfig {
                    transport: Some(Arc::new(Offline)),
                    ..NetConfig::default()
                },
                rt.clone(),
            )),
            factories: Default::default(),
            hooks: Default::default(),
        }
        .build_with(modules);
        rt.block_on(engine.ready());
        Self {
            rt,
            files,
            audio,
            db,
            engine,
        }
    }

    fn send(&self, intent: Intent) {
        self.engine.dispatch(intent);
        self.rt.run_until_idle();
    }

    fn home(&self, intent: HomeIntent) {
        self.send(Intent::Home(intent));
    }

    fn widget(&self, intent: WidgetIntent) {
        self.send(Intent::Widget(intent));
    }

    fn save(&self, text: &str) {
        self.widget(WidgetIntent::SaveOwn {
            id: None,
            manifest: manifest("user.test", text),
        });
    }

    fn mount(&self, name: &str, id: &str) {
        self.widget(WidgetIntent::Mount {
            instance: name.into(),
            id: WidgetId(id.into()),
            width: 20.0,
            height: 10.0,
            config: json!({"name":name}),
        });
    }

    fn text(&self, name: &str) -> String {
        match &self.engine.frame(name).borrow().root.block {
            Block::Text {
                value: TextValue::Fixed(s),
                ..
            } => s.clone(),
            other => panic!("expected text, got {other:?}"),
        }
    }

    fn inspect(&self, text: &str) -> String {
        self.rt
            .block_on(self.files.write(
                "/data/in/widget.json",
                serde_json::to_vec(&manifest("dev.example.test", text)).unwrap(),
            ))
            .unwrap();
        self.widget(WidgetIntent::Inspect {
            source: WidgetSource::Folder("/data/in".into()),
        });
        self.engine
            .slices()
            .widgets
            .borrow()
            .review
            .as_ref()
            .unwrap()
            .id
            .clone()
    }

    fn review(&self, doc: &HomeDoc) -> String {
        let bytes = pack::export(doc, None, &Default::default()).unwrap();
        self.home(HomeIntent::ImportPack {
            file: FileInput::Bytes(bytes),
        });
        self.engine
            .slices()
            .home
            .borrow()
            .pending_import
            .as_ref()
            .unwrap()
            .id
            .clone()
    }

    fn confirm(&self, review: String) {
        self.home(HomeIntent::ConfirmImport {
            review,
            grants: vec![],
            allow_hosts: vec![],
        });
    }
}

/// A script from a folder, its review and its place in the lobby.
#[test]
#[cfg(not(target_family = "wasm"))]
fn a_script_widget_runs_in_its_sandbox() {
    let k = Kit::new();
    let id = "dev.example.script";
    let mut raw = manifest(id, "");
    let fields = raw.as_object_mut().unwrap();
    fields.remove("view");
    fields.insert("main".into(), json!("main.js"));
    let main = "export default { render: ctx => text(`${ctx.config.name}: ${typeof ctx.playing}, ${typeof fetch}`) }";
    for (name, bytes) in [
        ("widget.json", serde_json::to_vec(&raw).unwrap()),
        ("main.js", main.into()),
    ] {
        k.rt.block_on(k.files.write(&format!("/data/in/{name}"), bytes))
            .unwrap();
    }
    k.widget(WidgetIntent::Inspect {
        source: WidgetSource::Folder("/data/in".into()),
    });
    let review = k.engine.slices().widgets.borrow().review.clone().unwrap();
    k.widget(WidgetIntent::Install {
        review: review.id,
        grants: vec![],
    });
    k.mount("first", id);
    // It has a thread of its own, which the clock of the tests does not know.
    let begun = std::time::Instant::now();
    while k.engine.frame("first").borrow().revision == 0 && begun.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        k.rt.run_until_idle();
    }
    assert_eq!(k.text("first"), "first: undefined, undefined");
}

#[test]
fn import_needs_confirmation() {
    let k = Kit::new();
    let original = k.engine.slices().home.borrow().doc.clone();
    let files = k.files.paths();
    let mut doc = HomeDoc {
        name: "First".into(),
        ..HomeDoc::default()
    };
    let first = k.review(&doc);
    doc.name = "Second".into();
    let second = k.review(&doc);
    k.confirm(first);
    assert_eq!(k.rt.block_on(k.engine.next_notice()).key, "widgets.review-replaced");
    assert_eq!(k.engine.slices().home.borrow().doc, original);
    assert_eq!(k.files.paths(), files);
    k.confirm(second);
    assert_eq!(k.engine.slices().home.borrow().doc.name, "Second");
    assert!(k.engine.slices().home.borrow().pending_import.is_none());

    let first = k.inspect("old");
    let second = k.inspect("reviewed");
    k.widget(WidgetIntent::Install {
        review: first,
        grants: vec![],
    });
    assert_eq!(k.rt.block_on(k.engine.next_notice()).key, "widgets.review-replaced");
    assert!(
        !k.engine
            .slices()
            .widgets
            .borrow()
            .installed
            .iter()
            .any(|w| w.id.0 == "dev.example.test")
    );
    k.rt.block_on(k.files.remove("/data/in")).unwrap();
    k.widget(WidgetIntent::Install {
        review: second,
        grants: vec![],
    });
    assert!(k.engine.slices().widgets.borrow().review.is_none());
    k.mount("example", "dev.example.test");
    assert_eq!(k.text("example"), "reviewed");
}

#[test]
fn widgets_mount_only_when_visible() {
    let k = Kit::new();
    let frame = k.engine.frame("tile");
    k.save("{system.time}");
    k.home(HomeIntent::Edit {
        op: EditOp::AddTile {
            layout: LayoutKind::Landscape,
            tile: tile("tile"),
        },
    });
    assert_eq!(frame.borrow().revision, 0);
    k.mount("tile", "user.test");
    let first = frame.borrow().revision;
    assert!(first > 0);
    k.rt.advance_ms(1200);
    assert!(frame.borrow().revision > first);
    k.widget(WidgetIntent::Unmount {
        instance: "tile".into(),
    });
    let retained = frame.borrow().clone();
    k.rt.advance_ms(2500);
    assert_eq!(*frame.borrow(), retained);
    k.home(HomeIntent::Edit {
        op: EditOp::RemoveTiles {
            layout: LayoutKind::Landscape,
            tiles: vec!["tile".into()],
        },
    });
    assert_eq!(frame.borrow().revision, 0);
}

#[test]
fn imported_action_is_limited() {
    let k = Kit::new();
    let mut doc = HomeDoc::default();
    let mut button = tile("button");
    button.widget = "button".into();
    button.actions.tap = Some(Action::new("app.open"));
    doc.layouts.landscape.tiles.push(button);
    doc.scene
        .reactions
        .push(serde_json::from_value(json!({"when":"tap","action":"app.open"})).unwrap());
    k.confirm(k.review(&doc));
    let loaded = k.engine.slices().home.borrow().doc.clone();
    for action in [
        loaded.layouts.landscape.tiles[0].actions.tap.clone().unwrap(),
        loaded.scene.reactions[0].action.clone().unwrap(),
    ] {
        assert_eq!(action.grants, Some(vec![]));
        k.home(HomeIntent::Act { action });
        let grants = Some(vec![Permission::Do { area: "queue".into() }]);
        k.home(HomeIntent::Act {
            action: Action {
                name: "app.command".into(),
                args: json!({"id":"sentinel"}),
                grants: grants.clone(),
            },
        });
        assert_eq!(
            k.rt.block_on(k.engine.next_request()),
            UiRequest::Command {
                id: "sentinel".into(),
                grants
            }
        );
    }

    let mut button = loaded.layouts.landscape.tiles[0].clone();
    button.actions.tap = Some(Action::new("app.open"));
    k.home(HomeIntent::Edit {
        op: EditOp::SetTile {
            layout: LayoutKind::Landscape,
            tile: button,
        },
    });
    let mut scene = loaded.scene.clone();
    scene.reactions[0].action = Some(Action::new("app.open"));
    k.home(HomeIntent::Edit {
        op: EditOp::SetScene { scene },
    });
    let edited = k.engine.slices().home.borrow().doc.clone();
    for action in [
        edited.layouts.landscape.tiles[0].actions.tap.clone().unwrap(),
        edited.scene.reactions[0].action.clone().unwrap(),
    ] {
        assert!(action.grants.is_none());
        k.home(HomeIntent::Act { action });
        assert_eq!(k.rt.block_on(k.engine.next_request()), UiRequest::Raise);
    }
}

#[test]
fn sounds_play() {
    let k = Kit::new();
    let sounds = || {
        k.audio
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                AudioCall::Sound { path, .. } => Some(path),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let file = SoundRef::File {
        path: "/data/press.wav".into(),
    };
    k.home(HomeIntent::Sound { sound: file.clone() });
    assert!(sounds().is_empty());
    let wav = audio_files::wav(&[0.1; 800], 8000, 1);
    k.rt.block_on(k.files.write("/data/press.wav", wav.clone())).unwrap();
    k.home(HomeIntent::Sound { sound: file });
    assert_eq!(sounds().len(), 1);
    let mut skin = (*k.engine.slices().home.borrow().skin).clone();
    skin.id = "user.sound".into();
    k.rt.block_on(k.files.write("/data/skins/user.sound/press.wav", wav.clone()))
        .unwrap();
    skin.sfx.insert("press".into(), "press.wav".into());
    k.home(HomeIntent::SaveSkin { skin });
    k.home(HomeIntent::Sound {
        sound: SoundRef::Skin { name: "press".into() },
    });
    assert_eq!(sounds().len(), 2);
    assert_eq!(sounds()[0], sounds()[1]);

    // A cached link works offline. ArtLoader verifies the fingerprint before handing the bytes to audio.
    let url = "https://example.test/short.wav";
    let hash = sha256_hex(&[url.as_bytes(), &[0], &wav].concat());
    let path = format!("/data/art/cache/{hash}.wav");
    k.rt.block_on(k.files.write(&path, wav.clone())).unwrap();
    k.rt.block_on(MediaRepo::new(k.db.clone()).save_art(ArtCacheEntry {
        url: url.into(),
        image_url: Some(url.into()),
        page_url: None,
        path: path.clone(),
        etag: None,
        width: 0,
        height: 0,
        bytes: wav.len() as u64,
        fetched_at: START,
        last_used_at: START,
    }))
    .unwrap();
    k.home(HomeIntent::Sound {
        sound: SoundRef::Link { url: url.into() },
    });
    assert_eq!(sounds().len(), 3);
    assert_eq!(sounds()[2], path);
}

#[test]
fn preview_stays_apart() {
    let k = Kit::new();
    k.save("saved");
    k.mount("tile", "user.test");
    let saved = k.files.paths();
    k.widget(WidgetIntent::Preview {
        instance: "builder".into(),
        manifest: manifest("user.test", "draft"),
        width: 14.0,
        height: 10.0,
        config: json!({}),
    });
    assert_eq!(k.text("builder"), "draft");
    assert_eq!(k.text("tile"), "saved");
    assert_eq!(k.files.paths(), saved);
    let id = WidgetId("user.test".into());
    assert_eq!(
        k.rt.block_on(k.engine.query(Query::WidgetManifest { id })).unwrap(),
        QueryResult::WidgetManifest(manifest("user.test", "saved"))
    );
    k.widget(WidgetIntent::Unmount {
        instance: "builder".into(),
    });
    assert_eq!(k.engine.frame("builder").borrow().revision, 0);
}

#[test]
fn saved_widget_updates_every_tile() {
    let k = Kit::new();
    k.save("old");
    for name in ["one", "two"] {
        k.mount(name, "user.test");
        assert_eq!(k.text(name), "old");
    }
    k.save("new {config.name}");
    for name in ["one", "two"] {
        assert_eq!(k.text(name), format!("new {name}"));
    }
    let node = k.engine.frame("one").borrow().root.common.press.clone().unwrap();
    k.widget(WidgetIntent::Press {
        instance: "one".into(),
        node,
    });
    assert_eq!(k.rt.block_on(k.engine.next_request()), UiRequest::Raise);
}

#[test]
fn pack_keeps_own_widgets_restricted_on_another_device() {
    let k = Kit::new();
    k.save("from pack");
    k.home(HomeIntent::Edit {
        op: EditOp::AddTile {
            layout: LayoutKind::Landscape,
            tile: tile("tile"),
        },
    });
    let preset = k
        .engine
        .slices()
        .home
        .borrow()
        .presets
        .iter()
        .find(|p| p.active)
        .unwrap()
        .id;
    let QueryResult::Bytes(bytes) = k.rt.block_on(k.engine.query(Query::ExportPack { preset })).unwrap() else {
        panic!("expected a pack");
    };
    let other = Kit::new();
    other.home(HomeIntent::ImportPack {
        file: FileInput::Bytes(bytes),
    });
    let review = other.engine.slices().home.borrow().pending_import.clone().unwrap();
    assert_eq!(review.widgets.len(), 1);
    assert!(
        other
            .engine
            .slices()
            .widgets
            .borrow()
            .installed
            .iter()
            .all(|w| w.origin == WidgetOrigin::Builtin)
    );
    assert_eq!(other.engine.frame("tile").borrow().revision, 0);
    other.confirm(review.id);
    let id = other
        .engine
        .slices()
        .home
        .borrow()
        .doc
        .layouts
        .landscape
        .tiles
        .iter()
        .find(|t| t.id == "tile")
        .unwrap()
        .widget
        .clone();
    let widgets = other.engine.slices().widgets.borrow().clone();
    let imported = widgets.installed.iter().find(|w| w.id.0 == id).unwrap();
    assert_eq!(imported.origin, WidgetOrigin::Installed);
    assert!(imported.grants.is_empty());
    other.mount("tile", &id);
    assert_eq!(other.text("tile"), "from pack");
    let node = other.engine.frame("tile").borrow().root.common.press.clone().unwrap();
    other.widget(WidgetIntent::Press {
        instance: "tile".into(),
        node,
    });
    assert!(
        other.engine.slices().widgets.borrow().problems["tile"]
            .iter()
            .any(|p| p.path == "press")
    );
}

struct SlowLists;

const MIDNIGHT: u64 = 18 * 3_600_000 + 30 * 60_000;

impl Modules for SlowLists {
    fn answer(&self, cx: EngineCx, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        let revision = cx.slices.library.get().revision;
        match query {
            Query::Bookmarks { .. } => Box::pin(async move {
                cx.rt.sleep_ms(200).await;
                Ok(QueryResult::Bookmarks(vec![Bookmark {
                    id: BookmarkId(1),
                    track: TrackId(1),
                    label: format!("row{revision}"),
                    start_ms: 0,
                    end_ms: None,
                    note: String::new(),
                    created_at: START,
                }]))
            }),
            Query::Stats { .. } => Box::pin(async move {
                Ok(QueryResult::Stats(StatsReport {
                    plays: revision as u32 + u32::from(cx.rt.mono_ms() >= MIDNIGHT),
                    ..StatsReport::default()
                }))
            }),
            _ => Filled.answer(cx, query),
        }
    }
}

#[test]
fn list_refresh_keeps_the_frame_and_stats_follow_local_midnight() {
    // FakePlatform is UTC+05:30. Give the clock two seconds before local midnight.
    let k = Kit::with(SlowLists, MIDNIGHT - 2_000);
    let mut raw = manifest("user.test", "{system.time|clock} {stats.plays} [{marks.0.title}]");
    raw["uses"] = json!(["stats", "library"]);
    raw["data"] = json!({"marks":{"from":"bookmarks","limit":1}});
    k.widget(WidgetIntent::SaveOwn {
        id: None,
        manifest: raw,
    });
    k.mount("tile", "user.test");
    assert_eq!(k.text("tile"), "23:59 0 []");
    k.rt.advance_ms(350);
    assert_eq!(k.text("tile"), "23:59 0 [row0]");
    k.engine
        .cx(Part::Library)
        .slices
        .library
        .update(|library| library.revision += 1);
    k.rt.advance_ms(150);
    assert_eq!(k.text("tile"), "23:59 1 [row0]");
    k.rt.advance_ms(350);
    assert_eq!(k.text("tile"), "23:59 1 [row1]");
    k.rt.advance_ms(1500);
    assert_eq!(k.text("tile"), "00:00 2 [row1]");
}
