//! Keep independent subscriptions for the scene, hero, tile pictures and clips.
//! A rectangle changing does not restart a download or discard the last good frame.

use std::collections::BTreeMap;

use au_contracts::engine::{CoverData, HomeSlice, SettingsSlice};
use au_contracts::error::ErrorCode;
use au_contracts::home::{ArtProblem, ArtRef, ArtState, HomeDoc};
use au_contracts::ids::CoverId;
use au_contracts::json::Problem;
use au_contracts::platform::Network;
use au_contracts::rt::TaskHandle;
use au_net::art::{ArtConfig, ArtLoader};
use au_store::media::MediaRepo;
use tokio::sync::{mpsc, watch};
use url::Url;

use crate::query::covers;
use crate::spine::EngineCx;

const BACKUP: &str = "dawn-relay";

#[derive(Default)]
pub(super) struct Loader(pub watch::Sender<Option<ArtLoader>>);

#[derive(PartialEq)]
pub(super) struct Choices {
    offline: bool,
    username: String,
    relay: String,
}

impl Choices {
    pub(super) fn from(settings: &SettingsSlice) -> Self {
        Self {
            offline: settings.privacy_offline_only(),
            username: settings.art_zerochan_user(),
            relay: settings.connect_relay(),
        }
    }

    fn loader(&self, cx: &EngineCx) -> Option<ArtLoader> {
        let network = if self.offline {
            watch::channel(Network::Offline).1
        } else {
            cx.platform.network()
        };
        let config = ArtConfig {
            zerochan_user: self.username.clone(),
            relay: Url::parse(&self.relay).ok(),
            ..ArtConfig::default()
        };
        let loader = ArtLoader::new(
            cx.net().ok()?.clone(),
            cx.files.clone(),
            MediaRepo::new(cx.db().ok()?.clone()),
            cx.rt.clone(),
            network,
            format!("{}/art", cx.platform.dirs().data),
            config,
        );
        Some(loader.with_platform(cx.platform.clone()))
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Scene,
    Hero,
    Picture(String),
}

struct Picture {
    source: ArtRef,
    path: String,
    state: ArtState,
    // A previous theme's background is useful only while the new one loads.
    borrowed_scene: bool,
    problem: Option<ArtProblem>,
    generation: u64,
    // Dropping the slot also drops the receiver, including while offline.
    _watcher: Option<TaskHandle>,
}

impl Picture {
    fn accept(&mut self, state: ArtState) {
        self.problem = match state {
            ArtState::Fallback { reason, .. } => Some(reason),
            _ => None,
        };
        if self.borrowed_scene && matches!(state, ArtState::Loading { .. }) {
            return;
        }
        if self.borrowed_scene || self.problem.is_none() || !matches!(self.state, ArtState::Ready { .. }) {
            self.borrowed_scene = false;
            self.state = state;
        }
    }
}

pub(super) type ResultMessage = (u64, ArtState);

pub(super) struct Pictures {
    slots: BTreeMap<Slot, Picture>,
    generation: u64,
    cover: Option<CoverId>,
    choices: Choices,
    loader: Option<ArtLoader>,
    tx: mpsc::UnboundedSender<ResultMessage>,
}

impl Pictures {
    pub(super) fn new(cx: &EngineCx, choices: Choices, tx: mpsc::UnboundedSender<ResultMessage>) -> Self {
        let loader = choices.loader(cx);
        cx.state::<Loader>().0.send_replace(loader.clone());
        Self {
            slots: BTreeMap::new(),
            generation: 0,
            cover: None,
            choices,
            loader,
            tx,
        }
    }

    pub(super) fn configure(&mut self, cx: &EngineCx, choices: Choices, doc: &HomeDoc) -> bool {
        if self.choices == choices {
            return false;
        }
        self.choices = choices;
        self.loader = self.choices.loader(cx);
        cx.state::<Loader>().0.send_replace(self.loader.clone());
        self.sync(cx, doc, false, true);
        true
    }

    pub(super) fn playing(&mut self, cx: &EngineCx, doc: &HomeDoc) -> bool {
        if self.cover == playing_cover(cx) || !self.slots.values().any(|slot| slot.source == ArtRef::Cover) {
            return false;
        }
        self.sync(cx, doc, false, false);
        true
    }

    pub(super) fn sync(&mut self, cx: &EngineCx, doc: &HomeDoc, retry: bool, links_changed: bool) {
        let cover = playing_cover(cx);
        let mut old = std::mem::take(&mut self.slots);
        let mut pins = Vec::new();
        for (key, (source, path)) in sources(doc) {
            if let ArtRef::Link { url, .. } = source {
                pins.push(url.clone());
            }
            let refresh = (self.cover != cover && matches!(source, ArtRef::Cover))
                || (links_changed && matches!(source, ArtRef::Link { .. }));
            let previous = match old.remove(&key) {
                Some(mut item) if item.source == *source && !refresh && (!retry || item.problem.is_none()) => {
                    item.path = path;
                    self.slots.insert(key, item);
                    continue;
                }
                other => other,
            };
            self.generation += 1;
            let mut item = Picture {
                source: source.clone(),
                path,
                state: loading(source),
                borrowed_scene: false,
                problem: None,
                generation: self.generation,
                _watcher: None,
            };
            if !matches!(source, ArtRef::Builtin { .. }) {
                if let Some(previous) = previous
                    && matches!(previous.state, ArtState::Ready { .. })
                {
                    item.borrowed_scene = key == Slot::Scene
                        && (previous.borrowed_scene
                            || previous.source != *source
                            || (item.source == ArtRef::Cover && self.cover != cover));
                    item.state = previous.state;
                }
                item._watcher = self.watch(cx, &mut item, cover);
            }
            self.slots.insert(key, item);
        }
        self.cover = cover;
        if let Some(loader) = &self.loader {
            loader.pin(&pins);
        }
    }

    fn watch(&self, cx: &EngineCx, item: &mut Picture, cover: Option<CoverId>) -> Option<TaskHandle> {
        let tx = self.tx.clone();
        let generation = item.generation;
        if item.source == ArtRef::Cover {
            let own = cx.clone();
            return Some(cx.spawn(async move {
                let state = match cover {
                    Some(id) => cover_state(&own, id).await.unwrap_or_else(fallback),
                    None => fallback(ArtProblem::NotFound),
                };
                let _ = tx.send((generation, state));
            }));
        }
        let Some(loader) = &self.loader else {
            let id = match &item.source {
                ArtRef::Link { fallback, .. } => fallback.clone(),
                _ => BACKUP.to_owned(),
            };
            item.accept(ArtState::Fallback {
                id,
                reason: ArtProblem::Offline,
            });
            return None;
        };
        // The engine has no window size. Keep detail up to a 4K long edge.
        let mut events = loader.load(&item.source, 2048);
        Some(cx.spawn(async move {
            while events.changed().await.is_ok() {
                if tx.send((generation, events.borrow_and_update().clone())).is_err() {
                    break;
                }
            }
        }))
    }

    pub(super) fn receive(&mut self, (generation, state): ResultMessage) -> bool {
        let Some(item) = self.slots.values_mut().find(|item| item.generation == generation) else {
            return false;
        };
        item.accept(state);
        true
    }

    pub(super) fn show(&self, slice: &mut HomeSlice) {
        slice.hero = ArtState::Loading {
            fallback: BACKUP.into(),
        };
        slice.pictures.clear();
        for (key, item) in &self.slots {
            match key {
                Slot::Scene => slice.scene = item.state.clone(),
                Slot::Hero => slice.hero = item.state.clone(),
                Slot::Picture(id) => {
                    slice.pictures.insert(id.clone(), item.state.clone());
                }
            }
            if let Some(reason) = item.problem {
                slice.problems.push(Problem {
                    path: item.path.clone(),
                    message: format!("{reason:?}"),
                });
            }
        }
    }
}

/// A picture of a lobby that is not in use, small, and only as long as somebody waits for it.
pub(super) async fn small(cx: &EngineCx, art: Option<&ArtRef>) -> ArtState {
    let Some(art) = art else {
        return fallback(ArtProblem::NotFound);
    };
    match art {
        ArtRef::Builtin { .. } => loading(art),
        ArtRef::Cover => match playing_cover(cx) {
            Some(id) => cover_state(cx, id).await.unwrap_or_else(fallback),
            None => fallback(ArtProblem::NotFound),
        },
        _ => {
            let Some(loader) = cx.art_loader() else {
                return fallback(ArtProblem::Offline);
            };
            let mut events = loader.load(art, 1024);
            while matches!(*events.borrow(), ArtState::Loading { .. }) {
                if events.changed().await.is_err() {
                    break;
                }
            }

            events.borrow().clone()
        }
    }
}

fn sources(doc: &HomeDoc) -> BTreeMap<Slot, (&ArtRef, String)> {
    let mut map = BTreeMap::from([(Slot::Scene, (&doc.scene.art, "scene.art".into()))]);
    if let Some(hero) = &doc.hero {
        map.insert(Slot::Hero, (&hero.art, "hero.art".into()));
    }
    for (name, reactions) in [
        ("scene", doc.scene.reactions.as_slice()),
        (
            "hero",
            doc.hero.as_ref().map_or(&[][..], |hero| hero.reactions.as_slice()),
        ),
    ] {
        for (i, reaction) in reactions.iter().enumerate() {
            if let Some(clip) = &reaction.clip {
                // A native skeleton is a multi-file pack. Sending each cue to
                // the image loader would report four spurious decode errors.
                if name == "hero" && au_home::react::spine_path(clip).is_some() {
                    continue;
                }
                map.insert(
                    Slot::Picture(format!("{name}/{i}")),
                    (clip, format!("{name}.reactions[{i}].clip")),
                );
            }
        }
    }
    for (name, layout) in [
        ("landscape", &doc.layouts.landscape),
        ("portrait", &doc.layouts.portrait),
    ] {
        for (i, tile) in layout.tiles.iter().enumerate() {
            if let Some(art) = &tile.style.picture {
                map.entry(Slot::Picture(tile.id.clone()))
                    .or_insert_with(|| (art, format!("layouts.{name}.tiles[{i}].style.picture")));
            }
        }
    }
    map
}

#[test]
fn local_spine_cues_bypass_image_decode_but_portraits_and_movie_cues_do_not() {
    let mut doc = au_home::presets::builtin_presets().expect("presets").remove(0);
    let hero = doc.hero.as_mut().expect("portrait");
    hero.reactions = serde_json::from_value(serde_json::json!([
        {"when":"playing","clip":{"kind":"file","path":"hero.skel"}},
        {"when":"paused","clip":{"kind":"file","path":"hero.JSON"}},
        {"when":"tap","clip":{"kind":"file","path":"touch.webp"}}
    ]))
    .expect("cues");
    let sources = sources(&doc);
    assert!(sources.contains_key(&Slot::Hero));
    assert!(!sources.contains_key(&Slot::Picture("hero/0".into())));
    assert!(!sources.contains_key(&Slot::Picture("hero/1".into())));
    assert!(sources.contains_key(&Slot::Picture("hero/2".into())));
}

fn loading(source: &ArtRef) -> ArtState {
    let fallback = match source {
        ArtRef::Builtin { id } => id.clone(),
        ArtRef::Link { fallback, .. } => fallback.clone(),
        _ => BACKUP.into(),
    };
    ArtState::Loading { fallback }
}

fn fallback(reason: ArtProblem) -> ArtState {
    ArtState::Fallback {
        id: BACKUP.into(),
        reason,
    }
}

fn playing_cover(cx: &EngineCx) -> Option<CoverId> {
    cx.slices.playback.get().track.as_ref()?.cover
}

pub(super) async fn cover_state(cx: &EngineCx, id: CoverId) -> Result<ArtState, ArtProblem> {
    let cache = covers::covers(cx).map_err(|_| ArtProblem::NotFound)?;
    let data = cache.get(id, 1024).await.map_err(|error| match error.code {
        ErrorCode::Offline => ArtProblem::Offline,
        ErrorCode::PermissionDenied => ArtProblem::Blocked,
        _ => ArtProblem::NotFound,
    })?;
    let (path, bytes) = match data {
        CoverData::Path(path) => {
            let bytes = cx.files.read(&path).await.map_err(|_| ArtProblem::NotFound)?;
            (path, bytes)
        }
        CoverData::Bytes(bytes) => {
            let path = format!("{}/home/cover-{}.jpg", cx.platform.dirs().cache, id.0);
            cx.files
                .write(&path, bytes.clone())
                .await
                .map_err(|_| ArtProblem::Blocked)?;
            (path, bytes)
        }
        _ => return Err(ArtProblem::NotFound),
    };
    let image = au_net::images::decode(&bytes, 1024).map_err(|_| ArtProblem::NotAnImage)?;
    Ok(ArtState::Ready {
        path,
        width: image.width,
        height: image.height,
        moving: false,
        page: None,
    })
}
