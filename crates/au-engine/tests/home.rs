//! The lobby as seen by a screen, with the same disk across engine restarts.
#![cfg(test)]

use std::sync::Arc;

use au_contracts::engine::{EngineApi, HomeIntent, HomeSlice, Intent, NoticeLevel, Query, QueryResult, UiRequest};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{
    Action, ArtProblem, ArtRef, ArtState, EditOp, HomeDoc, LayoutKind, Motion, Rect, Tile, TileMove,
};
use au_contracts::ids::PresetId;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::platform::Files;
use au_contracts::rt::BoxFut;
use au_contracts::widget::Permission;
use au_engine::{Engine, EngineBuilder};
use au_net::http::{BodyStream, Net, NetConfig, Transport, TransportRequest};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::settings::SettingsRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime};
use serde_json::json;

struct Offline;

impl Transport for Offline {
    fn execute(&self, _: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::Offline, "no network in this fixture")) })
    }
}

struct Kit {
    rt: Arc<FakeRuntime>,
    files: Arc<FakeFiles>,
    platform: Arc<FakePlatform>,
    db: Db,
    repo: SettingsRepo,
}

impl Kit {
    fn new() -> Self {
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
        Self {
            rt,
            files: FakeFiles::new(),
            platform: FakePlatform::new(),
            repo: SettingsRepo::new(db.clone()),
            db,
        }
    }

    fn start(&self) -> Engine {
        let engine = EngineBuilder {
            rt: self.rt.clone(),
            platform: self.platform.clone(),
            files: self.files.clone(),
            db: Some(self.db.clone()),
            net: Some(Net::new(
                NetConfig {
                    transport: Some(Arc::new(Offline)),
                    ..NetConfig::default()
                },
                self.rt.clone(),
            )),
            audio: FakeAudio::new(self.rt.clone()),
            factories: Default::default(),
            hooks: Default::default(),
        }
        .build();
        self.rt.block_on(engine.ready());
        engine
    }

    fn seed(&self, raw: &'static str, builtin: bool) -> PresetId {
        self.rt
            .block_on(self.db.write("seed", move |tx| {
                tx.execute(
                    "INSERT INTO home_presets(name, doc_json, builtin, active, updated_at)
                 VALUES ('First', ?1, ?2, 1, 0)",
                    [Some(raw), builtin.then_some("first")],
                )?;
                Ok(PresetId(tx.last_insert_rowid()))
            }))
            .unwrap()
    }

    fn send(&self, engine: &Engine, intent: HomeIntent) {
        engine.dispatch(Intent::Home(intent));
        self.rt.run_until_idle();
    }

    fn edit(&self, engine: &Engine, op: EditOp) {
        self.send(engine, HomeIntent::Edit { op });
    }

    fn saved(&self, id: PresetId) -> HomeDoc {
        self.rt.block_on(self.repo.preset(id)).unwrap()
    }
}

const BUILT_IN: usize = 13;

fn home(engine: &Engine) -> Arc<HomeSlice> {
    engine.slices().home.borrow().clone()
}

fn active(engine: &Engine) -> PresetId {
    home(engine).presets.iter().find(|row| row.active).unwrap().id
}

fn motion(beat: f32) -> EditOp {
    EditOp::SetMotion {
        motion: Motion {
            beat,
            ..Motion::default()
        },
    }
}

#[test]
fn edits_are_saved_after_a_pause() {
    let kit = Kit::new();
    let id = kit.seed("{}", false);
    let engine = kit.start();
    kit.edit(&engine, motion(0.4));
    assert_eq!(home(&engine).doc.motion.beat, 0.4);
    kit.rt.advance_ms(700);
    kit.edit(&engine, motion(0.6));
    kit.rt.advance_ms(799);
    assert_eq!(kit.saved(id).motion.beat, 1.0);
    kit.rt.advance_ms(1);
    assert_eq!(kit.saved(id).motion.beat, 0.6);
    engine.dispatch(Intent::Home(HomeIntent::Edit { op: motion(0.2) }));
    kit.rt.block_on(engine.shutdown());
    assert_eq!(kit.saved(id).motion.beat, 0.2);
}

#[test]
fn editing_a_builtin_makes_a_copy() {
    for (raw, builtin) in [
        (r#"{ "name": "First" }"#, true),
        (r#"{ "schema": 99, "future": 100 }"#, false),
        (
            r#"{ "layouts": { "landscape": { "tiles": [{"id":"a","widget":"x"}] } } }"#,
            false,
        ),
    ] {
        let kit = Kit::new();
        let original = kit.seed(raw, builtin);
        let engine = kit.start();
        assert!(home(&engine).copy_on_edit);
        kit.edit(&engine, motion(1.0));
        assert!(home(&engine).copy_on_edit);
        assert_eq!(active(&engine), original);
        kit.edit(&engine, motion(0.3));
        assert!(!home(&engine).copy_on_edit);
        assert_eq!(home(&engine).doc.motion.beat, 0.3);
        kit.rt.advance_ms(799);
        assert_eq!(kit.rt.block_on(kit.repo.presets()).unwrap().len(), 1 + BUILT_IN);
        kit.rt.advance_ms(1);
        let copy = active(&engine);
        assert_ne!(copy, original);
        assert_eq!(kit.saved(copy).schema, HomeDoc::SCHEMA);
        assert_eq!(kit.saved(copy).motion.beat, 0.3);
        kit.send(&engine, HomeIntent::Undo);
        assert_eq!(active(&engine), copy);
        kit.rt.block_on(engine.shutdown());
        assert_eq!(kit.rt.block_on(kit.repo.preset_json(original)).unwrap(), raw);
    }
}

#[test]
fn broken_saved_document_falls_back() {
    let kit = Kit::new();
    let broken = kit.seed("{ not JSON", false);
    let engine = kit.start();
    assert_ne!(active(&engine), broken);
    let slice = home(&engine);
    assert_eq!(slice.skin.id, "aurestia.signal");
    assert!(!slice.doc.layouts.landscape.tiles.is_empty());
    assert_eq!(slice.doc.scene.art, ArtRef::Cover);
    assert!(
        kit.files
            .paths()
            .iter()
            .any(|path| kit.rt.block_on(kit.files.read(path)).unwrap() == b"{ not JSON")
    );
}

#[test]
fn built_in_lobbies_are_there_once() {
    let kit = Kit::new();
    let engine = kit.start();
    let slice = home(&engine);
    assert_eq!(slice.doc.id, "aurestia.signal");
    assert!(slice.copy_on_edit && slice.presets.iter().all(|row| row.builtin));
    assert_eq!(slice.presets.len(), BUILT_IN);
    kit.rt.block_on(engine.shutdown());
    let again = kit.start();
    assert_eq!(home(&again).presets, slice.presets);
}

#[test]
fn undo_and_redo_after_a_restart() {
    let kit = Kit::new();
    let id = kit.seed(
        r#"{"layouts":{"landscape":{"tiles":[{"id":"a","widget":"x","rect":[1,2,10,8]}]}}}"#,
        false,
    );
    let engine = kit.start();
    let layout = LayoutKind::Landscape;
    for n in 2..=40 {
        let x = n as f32;
        let rect = Rect {
            x,
            y: 2.0,
            w: x + 10.0,
            h: 8.0,
        };
        kit.edit(
            &engine,
            EditOp::MoveTiles {
                layout,
                tiles: vec![TileMove { id: "a".into(), rect }],
            },
        );
        assert_eq!(home(&engine).doc.layouts.landscape.tiles[0].rect, rect);
        kit.rt.advance_ms(16);
    }
    let mut resized = home(&engine).doc.layouts.landscape.tiles[0].clone();
    resized.rect.h = 20.0;
    kit.edit(&engine, EditOp::SetTile { layout, tile: resized });
    kit.send(&engine, HomeIntent::Undo);
    assert_eq!(home(&engine).doc.layouts.landscape.tiles[0].rect.x, 1.0);
    assert!(!home(&engine).can_undo && home(&engine).can_redo);
    kit.send(&engine, HomeIntent::Redo);
    assert_eq!(home(&engine).doc.layouts.landscape.tiles[0].rect.x, 40.0);
    assert_eq!(home(&engine).doc.layouts.landscape.tiles[0].rect.h, 20.0);
    kit.rt.advance_ms(800);
    let mut second = home(&engine).doc.layouts.landscape.tiles[0].clone();
    second.rect.h = 30.0;
    kit.edit(&engine, EditOp::SetTile { layout, tile: second });
    kit.send(&engine, HomeIntent::Undo);
    assert_eq!(home(&engine).doc.layouts.landscape.tiles[0].rect.h, 20.0);
    kit.edit(&engine, motion(0.9));
    assert!(!home(&engine).can_redo);
    kit.send(&engine, HomeIntent::Undo);
    kit.send(&engine, HomeIntent::Redo);
    assert_eq!(home(&engine).doc.motion.beat, 0.9);
    assert_eq!(kit.saved(id).motion.beat, 1.0);
    let seen = home(&engine).doc.clone();
    kit.rt.block_on(engine.shutdown());
    assert_eq!(&kit.saved(id), seen.as_ref());
    let again = kit.start();
    assert_eq!(home(&again).doc, seen);
    assert!(!home(&again).can_undo && !home(&again).can_redo);
    kit.send(&again, HomeIntent::Undo);
    kit.send(&again, HomeIntent::Redo);
    assert_eq!(home(&again).doc, seen);
}

#[test]
fn presets() {
    let kit = Kit::new();
    let engine = kit.start();
    let first = active(&engine);
    let beat = home(&engine).doc.motion.beat;
    kit.send(&engine, HomeIntent::SaveAs { name: "Night".into() });
    let second = active(&engine);
    assert_ne!(first, second);
    kit.send(
        &engine,
        HomeIntent::Rename {
            preset: second,
            name: "Dusk".into(),
        },
    );
    kit.edit(&engine, motion(0.2));
    kit.send(&engine, HomeIntent::Delete { preset: second });
    assert_eq!(active(&engine), second);
    kit.send(&engine, HomeIntent::Apply { preset: first });
    assert_eq!(home(&engine).doc.motion.beat, beat);
    kit.send(&engine, HomeIntent::Apply { preset: second });
    assert_eq!(home(&engine).doc.name, "Dusk");
    assert_eq!(home(&engine).doc.motion.beat, 0.2);
    kit.send(&engine, HomeIntent::Apply { preset: first });
    kit.send(&engine, HomeIntent::Delete { preset: second });
    assert_eq!(home(&engine).presets.len(), BUILT_IN);
    assert_eq!(kit.rt.block_on(kit.repo.presets()).unwrap(), home(&engine).presets);
}

#[test]
fn changed_builtin_skin_is_a_copy() {
    let kit = Kit::new();
    let engine = kit.start();
    let original = home(&engine).skin.clone();
    let mut skin = (*original).clone();
    skin.name = "Twilight".into();
    kit.send(&engine, HomeIntent::SaveSkin { skin });
    let id = home(&engine).skin.id.clone();
    assert!(id.starts_with("user."));
    assert!(home(&engine).skins.contains(&original));
    assert_eq!(home(&engine).doc.skin.id, id);
    kit.rt.block_on(engine.shutdown());
    let again = kit.start();
    assert_eq!(home(&again).skin.name, "Twilight");
    kit.send(&again, HomeIntent::DeleteSkin { id: id.clone() });
    assert_eq!(home(&again).skin, original);
    assert_eq!(home(&again).doc.skin.id, "aurestia.signal");
    assert!(!home(&again).skins.iter().any(|skin| skin.id == id));
}

#[test]
fn act_runs_any_action() {
    let kit = Kit::new();
    let engine = kit.start();
    let first = active(&engine);
    kit.send(&engine, HomeIntent::SaveAs { name: "Second".into() });
    let act = |name: &str, args, grants| {
        kit.send(
            &engine,
            HomeIntent::Act {
                action: Action {
                    name: name.into(),
                    args,
                    grants,
                },
            },
        );
    };
    act("home.preset", json!({"to": first}), Some(vec![]));
    assert_ne!(active(&engine), first);
    let grants = Some(vec![Permission::Do { area: "app".into() }]);
    act("home.preset", json!({"to": first}), grants.clone());
    assert_eq!(active(&engine), first);
    act("app.open", json!({"page":"player"}), Some(Vec::new()));
    act("app.open", json!({"page":"album","id":9}), None);
    assert_eq!(
        kit.rt.block_on(engine.next_request()),
        UiRequest::Open {
            route: Route {
                kind: RouteKind::Album,
                id: Some(9),
                text: None
            },
        }
    );
    for allowed in [
        grants,
        Some(vec![Permission::Do { area: "queue".into() }]),
        Some(Vec::new()),
        None,
    ] {
        act("app.command", json!({"id":"test"}), allowed.clone());
        assert_eq!(
            kit.rt.block_on(engine.next_request()),
            UiRequest::Command {
                id: "test".into(),
                grants: allowed
            }
        );
    }
    act("no.such.action", json!({}), None);
    let notice = kit.rt.block_on(engine.next_notice());
    assert_eq!(notice.level, NoticeLevel::Info);
    assert_eq!(notice.key, "home.unknown-action");
}

#[test]
fn blob_reads_only_our_files() {
    let kit = Kit::new();
    let engine = kit.start();
    kit.rt.block_on(kit.files.write("/cache/picture", vec![1, 2])).unwrap();
    let read = |path: &str| kit.rt.block_on(engine.query(Query::Blob { path: path.into() }));
    assert_eq!(read("/cache/picture").unwrap(), QueryResult::Bytes(vec![1, 2]));
    for path in [
        "/other/path",
        "/cache/../outside",
        "/cache2/picture",
        r"/data\..\outside",
    ] {
        assert_eq!(read(path).unwrap_err().code, ErrorCode::NotFound);
    }
    let preview = kit.rt.block_on(engine.query(Query::ArtPreview {
        link: "file:///cache/picture".into(),
    }));
    assert_eq!(preview.unwrap(), QueryResult::ArtPreview(Err(ArtProblem::Blocked)));
    let preview = kit.rt.block_on(engine.query(Query::ArtPreview {
        link: "https://art.test/image".into(),
    }));
    assert_eq!(preview.unwrap(), QueryResult::ArtPreview(Err(ArtProblem::Offline)));
}

/// The app's own storage holds nothing outside its folders, so a picked file comes through the platform.
#[test]
fn a_picture_or_video_picked_from_any_folder_is_loaded_and_kept() {
    const PICKED: &str = "D:/Videos/warm up/idle.gif";
    let frame = b"!\xf9\x04\0\x0a\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0";
    let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
    gif.extend_from_slice(frame);
    gif.extend_from_slice(frame);
    gif.push(b';');
    let kit = Kit::new();
    kit.platform.choose(PICKED, gif.clone());
    let engine = kit.start();
    let file = json!({"kind": "file", "path": PICKED});
    let hero = serde_json::from_value(json!({
        "art": file,
        "reactions": [{"when": "playing", "clip": file}],
    }))
    .unwrap();
    kit.edit(&engine, EditOp::SetHero { hero: Some(hero) });
    let home = home(&engine);
    for art in [&home.hero, &home.pictures["hero/0"]] {
        let ArtState::Ready { path, moving: true, .. } = art else {
            panic!("the picked file did not load");
        };
        assert_eq!(kit.rt.block_on(kit.files.read(path)).unwrap(), gif);
    }
}

#[test]
fn a_failed_scene_replacement_falls_back_without_losing_the_hero_or_tiles() {
    let kit = Kit::new();
    let engine = kit.start();
    // One black pixel.
    let gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0;";
    kit.rt.block_on(kit.files.write("/data/good", gif.to_vec())).unwrap();
    let layout = LayoutKind::Landscape;
    let mut tile: Tile = serde_json::from_value(json!({"id":"a","widget":"x","rect":[1,2,10,8]})).unwrap();
    kit.edit(
        &engine,
        EditOp::AddTile {
            layout,
            tile: tile.clone(),
        },
    );
    let mut set = |path: &str| {
        let art = ArtRef::File { path: path.into() };
        let mut scene = home(&engine).doc.scene.clone();
        scene.art = art.clone();
        kit.edit(&engine, EditOp::SetScene { scene });
        let hero = serde_json::from_value(json!({"art": art})).unwrap();
        kit.edit(&engine, EditOp::SetHero { hero: Some(hero) });
        tile.style.picture = Some(art);
        kit.edit(
            &engine,
            EditOp::SetTile {
                layout,
                tile: tile.clone(),
            },
        );
        home(&engine)
    };
    let good = set("/data/good");
    for art in [&good.scene, &good.hero, &good.pictures["a"]] {
        assert!(matches!(
            art,
            ArtState::Ready {
                width: 1,
                height: 1,
                ..
            }
        ));
    }
    let failed = set("/data/missing");
    assert!(matches!(
        failed.scene,
        ArtState::Fallback {
            reason: ArtProblem::NotFound,
            ..
        }
    ));
    assert_eq!(failed.hero, good.hero);
    assert_eq!(failed.pictures, good.pictures);
    for path in ["scene.art", "hero.art", "].style.picture"] {
        assert!(
            failed
                .problems
                .iter()
                .any(|p| p.path.ends_with(path) && p.message.contains("NotFound"))
        );
    }
    kit.rt.block_on(kit.files.write("/data/missing", gif.to_vec())).unwrap();
    kit.send(&engine, HomeIntent::RetryArt);
    assert!(home(&engine).problems.is_empty());
    assert_eq!(home(&engine).scene, good.scene, "retry restores the imported image");
}
