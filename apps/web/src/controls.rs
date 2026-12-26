//! Native HTML controls are clients of the same EngineApi as the canvas.

use au_contracts::engine::{
    DownloadIntent, DownloadState, EngineApi, Intent, PlayStatus, PlayTarget, PlaybackIntent, Quality, Query,
    QueryResult, QueueIntent, SourceIntent, Start,
};
use au_contracts::error::{CoreError, ErrorCode};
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
    fn playback(title: &str, playing: bool, position: u32, duration: u32, download: &str, play: u64);
    fn catalogue(tracks: u32, folders: &str);
    #[wasm_bindgen(js_name = confirmCopy)]
    fn confirm_copy(size: f64) -> bool;
}

pub fn follow(engine: &dyn EngineApi) {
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
                let track = now.track.as_ref();
                let download = track.map_or("", |track| download_state(&files.items, track.id));
                let duration = if now.duration_ms == 0 {
                    track.map_or(0, |track| track.duration_ms)
                } else {
                    now.duration_ms
                };
                playback(
                    track.map_or("", |track| &track.title),
                    matches!(
                        now.status,
                        PlayStatus::Loading | PlayStatus::Playing | PlayStatus::Buffering
                    ),
                    now.position_ms,
                    duration,
                    download,
                    now.play,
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

fn download_state(items: &[au_contracts::engine::DownloadItem], track: TrackId) -> &'static str {
    let mut state = "";
    for item in items.iter().filter(|item| item.track == track) {
        match item.state {
            DownloadState::Done => return "saved",
            DownloadState::Running | DownloadState::Queued => state = "saving",
            DownloadState::Paused | DownloadState::Failed if state.is_empty() => {
                state = match item.error.as_ref().map(|error| &error.code) {
                    Some(ErrorCode::StorageFull) => "full",
                    None if item.state == DownloadState::Paused => "paused",
                    _ => "failed",
                };
            }
            _ => {}
        }
    }
    state
}

fn folder_error(error: CoreError) -> JsValue {
    match error.code {
        ErrorCode::StorageFull => "full".into(),
        _ => "folder".into(),
    }
}

#[wasm_bindgen]
impl Browser {
    pub fn transport(&self, action: &str) {
        let intent = match action {
            "toggle" => PlaybackIntent::Toggle,
            "next" => PlaybackIntent::Next,
            "previous" => PlaybackIntent::Previous,
            _ => return,
        };
        self.engine.dispatch(Intent::Playback(intent));
    }

    pub fn seek(&self, play: u64, ms: u32) {
        self.engine.dispatch(Intent::Playback(PlaybackIntent::SeekTo {
            ms,
            play,
            sequence: self.engine.next_seek_sequence(),
        }));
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
                files.copy_into(key).await.map_err(folder_error)?;
            }
            Err(e) if e.code == ErrorCode::Cancelled => return Ok(()),
            Err(error) => return Err(folder_error(error)),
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
