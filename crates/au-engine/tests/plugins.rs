//! A plugin from its folder to its songs. The plugin is this test program itself, started a second time.
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use au_audio::output::NullSink;
use au_contracts::engine::{
    EngineApi, Intent, PluginChange, PluginState, PluginStatus, Query, QueryResult, SourceIntent, SourcesSlice,
};
use au_contracts::platform::Secret;
use au_contracts::provider::Capabilities;
use au_contracts::rt::Runtime;
use au_engine::compose::desktop::{Desktop, with_keychain};
use au_platform::paths::Paths;
use au_platform::runtime::TokioRuntime;
use au_platform::secrets::MemoryKeychain;
use serde_json::{Value, json};
use tokio::sync::oneshot;

/// The plugin itself. In an ordinary test run nobody gave it a port, and it has nothing to do.
#[test]
fn plugin_program() {
    let Ok(port) = std::env::var("AURESTIA_PLUGIN_PORT") else {
        return;
    };
    let token = std::env::var("AURESTIA_PLUGIN_TOKEN").expect("a token");
    let settings: Value =
        serde_json::from_str(&std::env::var("AURESTIA_PLUGIN_SETTINGS").expect("settings")).expect("JSON");
    if settings["mood"] == "broken" {
        eprintln!("cannot play in this mood");
        std::process::exit(3);
    }
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("the port it was given");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut reader = BufReader::new(stream.try_clone().expect("a second handle"));
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                break;
            }
            lines.push(line.trim().to_owned());
        }
        let Some(asked) = lines.first().cloned() else { continue };
        let allowed = lines
            .iter()
            .any(|line| line.to_lowercase().starts_with("authorization:") && line.contains(&token));
        let (status, body) = if asked.starts_with("GET /manifest") {
            let body = json!({ "asp": 1, "id": "lantern", "name": "Lantern Radio", "version": "1", "auth": "bearer",
                "capabilities": ["search", "stream"], "indexable": false });
            ("200 OK", body)
        } else if !allowed {
            (
                "401 Unauthorized",
                json!({ "code": "unauthorized", "message": "no token" }),
            )
        } else if asked.starts_with("GET /search") {
            let title = format!(
                "{} {}",
                settings["mood"].as_str().unwrap_or("?"),
                settings["key"].as_str().unwrap_or("?")
            );
            (
                "200 OK",
                json!({ "items": [{ "id": "1", "title": title, "artists": ["Nobody"], "durationMs": 1000 }] }),
            )
        } else {
            ("200 OK", json!({ "ok": true, "items": [] }))
        };
        let body = body.to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}

fn write_plugin(folder: &Path) {
    std::fs::create_dir_all(folder).expect("the folder of the plugin");
    let program = std::env::current_exe().expect("this program");
    let manifest = json!({
        "id": "lantern", "name": "Lantern Radio", "version": "1.0", "author": "Nobody", "icon": "music-note",
        "description": "Songs for a test", "page": "/setup",
        "run": [program, "--exact", "plugin_program", "--nocapture"],
        "settings": [
            { "key": "mood", "label": "Mood", "kind": "choice", "options": ["calm", "bright", "broken"], "default": "calm" },
            { "key": "key", "label": "Key", "kind": "secret" },
        ],
    });
    std::fs::write(folder.join("plugin.json"), manifest.to_string()).expect("the manifest");
}

/// The same plugin as a script in the sandbox.
const SCRIPT: &str = r#"
const { mood, key } = aurestia.settings;
if (mood === "broken") throw new Error("cannot play in this mood");
export default {
  search: () => [{ id: "1", title: `${mood} ${key}`, artists: ["Nobody"], durationMs: 1000 }],
  stream: ({ id }) => null,
  page: () => "<h1>Hello</h1>",
};"#;

fn write_script(folder: &Path) {
    write_plugin(folder);
    let file = folder.join("plugin.json");
    let mut manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("the manifest")).expect("JSON");
    let fields = manifest.as_object_mut().expect("an object");
    fields.remove("run");
    fields.insert("main".into(), "main.js".into());
    fields.insert("hosts".into(), json!(["api.example.com"]));
    std::fs::write(file, manifest.to_string()).expect("the manifest");
    std::fs::write(folder.join("main.js"), SCRIPT).expect("the script");
}

fn change(engine: &dyn EngineApi, change: PluginChange) {
    engine.dispatch(Intent::Source(SourceIntent::Plugin { change }));
}

async fn until(app: &Desktop, what: impl Fn(&SourcesSlice) -> bool) -> Arc<SourcesSlice> {
    let mut sources = app.engine.slices().sources.clone();
    let slice = tokio::time::timeout(Duration::from_secs(15), sources.wait_for(|slice| what(slice)));
    match slice.await {
        Ok(slice) => slice.expect("the engine lives").clone(),
        Err(_) => panic!(
            "it stayed like this: {:?}",
            app.engine.slices().sources.borrow().clone()
        ),
    }
}

fn only(slice: &SourcesSlice) -> &PluginStatus {
    assert_eq!(slice.plugins.len(), 1, "{slice:?}");
    &slice.plugins[0]
}

async fn found(app: &Desktop) -> Vec<String> {
    // It says what it can do when it is asked for the first time.
    let slice = until(app, |slice| {
        slice.sources[0].capabilities.contains(Capabilities::LIVE_SEARCH)
    })
    .await;
    let source = slice.sources[0].config.id;
    let answer = app.engine.query(Query::SearchSource {
        source,
        text: "any".into(),
        limit: 5,
    });
    match answer.await {
        Ok(QueryResult::Live(hits)) => hits.into_iter().map(|hit| hit.track.title).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_program_is_switched_on_set_up_and_off() {
    run(write_plugin);
}

#[test]
fn a_script_is_switched_on_set_up_and_off() {
    run(write_script);
}

fn run(write: fn(&Path)) {
    let rt = TokioRuntime::new().expect("runtime");
    let worker = rt.clone();
    let (done, result) = oneshot::channel();
    let _task = rt.spawn(
        "plugin test",
        Box::pin(async move {
            on_and_off(worker, write).await;
            done.send(()).expect("test still waiting");
        }),
    );
    result.blocking_recv().expect("plugin test finished");
}

async fn on_and_off(rt: Arc<dyn Runtime>, write: fn(&Path)) {
    let keychain = Arc::new(MemoryKeychain::default());
    let dir = tempfile::tempdir().expect("temporary profile");
    let paths = Paths::portable(dir.path());
    let folder = paths.config.join("plugins");
    write(&folder.join("lantern"));
    let open = || {
        with_keychain(
            paths.clone(),
            rt.clone(),
            Box::new(NullSink::new(rt.clone())),
            keychain.clone(),
        )
    };
    let app = open().await.expect("open desktop");

    let slice = until(&app, |slice| !slice.plugins.is_empty()).await;
    assert_eq!(slice.plugin_folder.as_deref(), folder.to_str());
    assert!(
        !only(&slice).on && only(&slice).state == PluginState::Off,
        "off until somebody wants it"
    );
    assert!(slice.sources.is_empty());

    change(
        app.engine.as_ref(),
        PluginChange::Toggle {
            id: "lantern".into(),
            on: true,
        },
    );
    let slice = until(&app, |slice| {
        slice.plugins.first().is_some_and(|p| p.state == PluginState::Running)
    })
    .await;
    let page = only(&slice).page.clone().expect("its page");
    assert!(
        page.starts_with("http://127.0.0.1:") && page.ends_with("/setup"),
        "{page}"
    );
    assert_eq!(slice.sources.len(), 1);
    assert_eq!(slice.sources[0].config.name, "Lantern Radio");
    assert_eq!(found(&app).await, ["calm "]);

    let set = |key: &str, value: &str| PluginChange::Set {
        id: "lantern".into(),
        key: key.into(),
        value: Some(Secret::new(value)),
    };
    change(app.engine.as_ref(), set("mood", "bright"));
    change(app.engine.as_ref(), set("key", "s3cret"));
    let slice = until(&app, |slice| {
        let plugin = &slice.plugins[0];
        plugin.state == PluginState::Running && plugin.options.iter().all(|option| option.kept)
    })
    .await;
    assert_eq!(only(&slice).options[0].value, "bright");
    assert_eq!(only(&slice).options[1].value, "", "a secret is never shown");
    let book = std::fs::read_to_string(folder.join("plugins.json")).expect("the choices");
    assert!(!book.contains("s3cret"), "{book}");
    assert_eq!(found(&app).await, ["bright s3cret"]);
    assert_eq!(slice.sources.len(), 1, "the same source again");
    app.shutdown().await;
    drop(app);

    let app = open().await.expect("open again");
    let slice = until(&app, |slice| {
        slice.plugins.first().is_some_and(|p| p.state == PluginState::Running)
    })
    .await;
    assert_eq!(slice.sources.len(), 1, "it starts by itself, as the same source");
    assert_eq!(found(&app).await, ["bright s3cret"]);

    change(app.engine.as_ref(), set("mood", "broken"));
    let failed = |slice: &SourcesSlice| matches!(&slice.plugins[0].state, PluginState::Failed { .. });
    let slice = until(&app, failed).await;
    let PluginState::Failed { message } = &only(&slice).state else {
        panic!("{slice:?}")
    };
    assert!(message.starts_with("cannot play in this mood"), "{message}");

    change(
        app.engine.as_ref(),
        PluginChange::Toggle {
            id: "lantern".into(),
            on: false,
        },
    );
    let slice = until(&app, |slice| !slice.sources[0].config.enabled).await;
    assert_eq!(only(&slice).state, PluginState::Off);
    app.shutdown().await;
}

/// Opt-in smoke test of the real release and script loader, using an isolated profile.
#[test]
#[ignore = "uses the public official release and starts the search-only script"]
fn install_from_official_catalog() {
    let rt = TokioRuntime::new().unwrap();
    let worker = rt.clone();
    let (done, result) = oneshot::channel();
    let _task = rt.spawn(
        "catalog test",
        Box::pin(async move {
            let dir = tempfile::tempdir().unwrap();
            let paths = Paths::portable(dir.path());
            let app = with_keychain(
                paths.clone(),
                worker.clone(),
                Box::new(NullSink::new(worker.clone())),
                Arc::new(MemoryKeychain::default()),
            )
            .await
            .unwrap();
            let answer = app
                .engine
                .query(Query::PluginCatalog {
                    repository: "https://github.com/E31n/Aurestia-Plugins".to_owned(),
                })
                .await
                .unwrap();
            let QueryResult::PluginCatalog(catalog) = answer else {
                panic!("expected catalog")
            };
            assert!(catalog.plugins.iter().any(|e| e.id == "youtube-music"));
            assert!(app.engine.slices().sources.borrow().plugins.is_empty());
            change(
                app.engine.as_ref(),
                PluginChange::Install {
                    repository: catalog.repository,
                    id: "youtube-music".into(),
                    digest: catalog.digest,
                },
            );
            let mut watch = app.engine.slices().sources.clone();
            let finished = tokio::time::timeout(
                Duration::from_secs(80),
                watch.wait_for(|s| s.plugin_install.as_ref().is_some_and(|i| !i.busy)),
            )
            .await
            .unwrap()
            .unwrap()
            .clone();
            assert_eq!(finished.plugin_install.as_ref().unwrap().error, None);
            let loaded = until(&app, |s| {
                s.plugins
                    .iter()
                    .any(|p| p.id == "youtube-music" && p.state == PluginState::Running)
            })
            .await;
            assert!(only(&loaded).on);
            change(
                app.engine.as_ref(),
                PluginChange::Toggle {
                    id: "youtube-music".into(),
                    on: false,
                },
            );
            until(&app, |s| !only(s).on).await;
            app.shutdown().await;
            done.send(()).unwrap();
        }),
    );
    result.blocking_recv().expect("catalog smoke test");
}
