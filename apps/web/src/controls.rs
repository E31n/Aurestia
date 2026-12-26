//! Native HTML controls are clients of the same EngineApi as the canvas.

use std::sync::Arc;

use au_contracts::engine::{
    DownloadIntent, DownloadState, EngineApi, Intent, PlayStatus, PlayTarget, PlaybackIntent, Quality, Query,
    QueryResult, QueueIntent, SourceIntent, Start,
};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::platform::Secret;
use au_contracts::provider::{SourceConfig, SourceKind};
use au_platform::web::{Selection, WebFolder};
use serde_json::json;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::page::Browser;

#[wasm_bindgen(js_namespace = Aurestia)]
extern "C" {
    fn playback(title: &str, playing: bool, position: u32, duration: u32, saved: bool);
    fn catalogue(tracks: u32, folders: &str);
    #[wasm_bindgen(js_name = confirmCopy)]
    fn confirm_copy(size: f64) -> bool;
}

pub fn follow(engine: Arc<dyn EngineApi>) {
    let slices = engine.slices();
    let mut player = slices.playback.clone();
    let mut downloads = slices.downloads.clone();
    let mut library = slices.library.clone();
    let mut sources = slices.sources.clone();
    spawn_local(async move {
        loop {
            {
                let now = player.borrow_and_update();
                let files = downloads.borrow_and_update();
                let saved = now.track.as_ref().is_some_and(|track| {
                    files
                        .items
                        .iter()
                        .any(|item| item.track == track.id && item.state == DownloadState::Done)
                });
                playback(
                    now.track.as_ref().map_or("", |track| &track.title),
                    matches!(now.status, PlayStatus::Playing | PlayStatus::Buffering),
                    now.position_ms,
                    now.duration_ms,
                    saved,
                );
            }
            let next = tokio::select! {
                result = player.changed() => result,
                result = downloads.changed() => result,
            };
            if next.is_err() {
                break;
            }
        }
    });
    spawn_local(async move {
        loop {
            let folders: Vec<_> = sources
                .borrow_and_update()
                .sources
                .iter()
                .filter(|source| source.config.kind == SourceKind::Local)
                .map(|source| {
                    json!([
                        source.config.id.0.to_string(),
                        source.config.options["roots"][0]["id"],
                        source.config.name
                    ])
                })
                .collect();
            catalogue(library.borrow_and_update().tracks, &json!(folders).to_string());
            let next = tokio::select! {
                result = library.changed() => result,
                result = sources.changed() => result,
            };
            if next.is_err() {
                break;
            }
        }
    });
}

#[wasm_bindgen]
impl Browser {
    pub fn transport(&self, action: &str, ms: u32) {
        let intent = match action {
            "toggle" => PlaybackIntent::Toggle,
            "next" => PlaybackIntent::Next,
            "previous" => PlaybackIntent::Previous,
            "seek" => PlaybackIntent::SeekTo {
                ms,
                play: self.engine.slices().playback.borrow().play,
                sequence: self.engine.next_seek_sequence(),
            },
            _ => return,
        };
        self.engine.dispatch(Intent::Playback(intent));
    }

    pub fn save(&self) {
        let track = self
            .engine
            .slices()
            .playback
            .borrow()
            .track
            .as_ref()
            .map(|track| track.id);
        if let Some(track) = track {
            self.platform.first_import();
            self.engine.dispatch(Intent::Download(DownloadIntent::Add {
                what: PlayTarget::Tracks(vec![track]),
                quality: Quality::Original,
            }));
        }
    }

    pub fn play(&self, track: i64) {
        self.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(track)]),
            start: Start::First,
            shuffle: None,
        }));
    }

    pub async fn search(&self, text: String) -> Result<String, JsValue> {
        let Ok(QueryResult::Search(hits)) = self.engine.query(Query::Search { text, limit: 50 }).await else {
            return Err("search".into());
        };
        let tracks: Vec<_> = hits
            .tracks
            .into_iter()
            .map(|track| (track.id.0.to_string(), track.title))
            .collect();
        Ok(json!(tracks).to_string())
    }

    pub async fn login(&self, kind: &str, address: String, username: String, password: String) -> Result<(), JsValue> {
        let kind = match kind {
            "subsonic" => SourceKind::Subsonic,
            "jellyfin" => SourceKind::Jellyfin,
            "plugin" => SourceKind::HttpPlugin,
            _ => return Err("server".into()),
        };
        let mut config = SourceConfig {
            id: SourceId(0),
            kind,
            enabled: true,
            priority: 0,
            name: String::new(),
            base_url: Some(address),
            username: (!username.is_empty()).then_some(username),
            options: json!({}),
        };
        let secret = (!password.is_empty()).then(|| Secret::new(password));
        let test = Query::TestSource {
            config: config.clone(),
            secret: secret.clone(),
        };
        let Ok(QueryResult::SourceHealth(health)) = self.engine.query(test).await else {
            return Err("server".into());
        };
        config.name = health.server_name;
        self.platform.first_import();
        self.engine
            .dispatch(Intent::Source(SourceIntent::Add { config, secret }));
        Ok(())
    }

    pub async fn pick(&self, key: &str, name: String) -> Result<(), JsValue> {
        if !self.local_files {
            return Err("folder".into());
        }
        match WebFolder::pick(key).await {
            Ok(Selection::Folder(_)) => {}
            Ok(Selection::Files(files)) => {
                if !confirm_copy(files.bytes() as f64) {
                    return Ok(());
                }
                files.copy_into(key).await.map_err(|_| JsValue::from_str("folder"))?;
            }
            Err(e) if e.code == ErrorCode::Cancelled => return Ok(()),
            Err(_) => return Err("folder".into()),
        }
        self.platform.first_import();
        let config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name,
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: json!({"roots":[{"id":key,"path":key}]}),
        };
        self.engine
            .dispatch(Intent::Source(SourceIntent::Add { config, secret: None }));
        Ok(())
    }

    pub async fn reconnect(&self, key: &str) -> Result<(), JsValue> {
        if !self.local_files {
            return Err("folder".into());
        }
        let root = WebFolder::restore(key).await.map_err(|_| JsValue::from_str("folder"))?;
        root.request_access().await.map_err(|_| JsValue::from_str("folder"))
    }
}
