//! One host per engine, owned by its widget handler.
//!
//! Register built-ins and saved packages from the installer before the first mount. Mount and preview
//! publish block frames synchronously. Forward topic changes to [WidgetHost::changed] and use the runtime
//! to wake at [WidgetHost::deadline] and call [WidgetHost::run_due]. In the same event loop select on
//! [WidgetHost::step] while [WidgetHost::busy]. Dispatch the effects from both press and step.
//! All futures stay in the host between polls, so other intents can resize or unmount a waiting tile.
//!
//! The engine supplies AppData clocks, statistics and queries. A slice can feed several topics:
//! playback feeds playing, lyrics and sound, sources feeds sources and playing. Forward clock and
//! statistics changes as system and stats. Only forward actual changes, including the library revision.

mod data;
mod policy;
mod script;
mod tile;

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::sync::Arc;
use std::task::Poll;

use au_contracts::engine::WidgetsSlice;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{ArtState, Size};
use au_contracts::widget::{Permission, WidgetFrame, WidgetKind, WidgetOrigin, WidgetReview, WidgetState};
use au_net::http::Net;
use serde_json::Value;
use tokio::sync::{Mutex, watch};

use self::data::Definition;
use self::script::Ports;
use self::tile::Tile;
use crate::catalog::{AppData, Resolved};

pub use self::script::{RenderCtx, Script, ScriptError, ScriptRunner, Storage};

/// English messages for the review UI. Pass the exact host as the network message's host argument.
pub const PERMISSIONS_EN: &str = include_str!("permissions.en.ftl");

pub fn permission_key(permission: &Permission) -> Option<String> {
    match permission {
        Permission::See { topic } => Some(format!("see-{topic}")),
        Permission::Do { area } => Some(format!("do-{area}")),
        Permission::Net { .. } => Some("network".into()),
        Permission::Storage => Some("storage".into()),
        _ => None,
    }
}

#[derive(Default)]
struct Stream {
    owner: String,
    tx: watch::Sender<Arc<WidgetFrame>>,
}

impl Stream {
    fn clear(&self) {
        self.tx.send_if_modified(|current| {
            if current.revision == 0 {
                return false;
            }
            *current = Arc::new(WidgetFrame {
                revision: current.revision.saturating_add(1),
                ..WidgetFrame::default()
            });
            true
        });
    }
}

pub struct WidgetHost {
    ports: Arc<Ports>,
    installed: BTreeMap<String, Arc<Definition>>,
    strikes: BTreeMap<String, Vec<u64>>,
    tiles: BTreeMap<String, Tile>,
    streams: BTreeMap<String, Stream>,
    widgets: watch::Sender<Arc<WidgetsSlice>>,
}

impl WidgetHost {
    pub fn new(source: Arc<dyn AppData>, net: Option<Arc<Net>>, storage: Storage) -> Self {
        Self {
            ports: Arc::new(Ports {
                app: source,
                runner: None,
                net,
                storage: Arc::new(storage),
                next_get: Arc::new(Mutex::new(BTreeMap::new())),
            }),
            installed: BTreeMap::new(),
            strikes: BTreeMap::new(),
            tiles: BTreeMap::new(),
            streams: BTreeMap::new(),
            widgets: watch::Sender::default(),
        }
    }

    /// Supply the sandbox at construction, before mounting any scripts. Without one they only say that they cannot run.
    pub fn with_runner(mut self, runner: Option<Arc<dyn ScriptRunner>>) -> Self {
        Arc::make_mut(&mut self.ports).runner = runner;
        self
    }

    pub fn frame(&mut self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.streams.entry(instance.into()).or_default().tx.subscribe()
    }

    pub fn widgets(&self) -> watch::Receiver<Arc<WidgetsSlice>> {
        self.widgets.subscribe()
    }

    /// Pass the result of Installer::review here. Clear on cancellation or confirmed install.
    /// A review never changes the registered version or authorizes execution.
    pub fn show_review(&mut self, review: Option<WidgetReview>) {
        self.widgets.send_if_modified(|slice| {
            if slice.review == review {
                return false;
            }
            Arc::make_mut(slice).review = review;
            true
        });
    }

    /// Trusted engine boundary. Use only built-in bytes or the active version and grants returned
    /// by Installer, including after an update, save or grant change. Read main via Installer::read_file.
    pub fn register(
        &mut self,
        raw: &Value,
        origin: WidgetOrigin,
        grants: &[Permission],
        main: Option<String>,
    ) -> Result<(), CoreError> {
        let def = Arc::new(Definition::new(raw, origin, grants, main)?);
        let id = def.info.id.0.clone();
        if def.info.kind == WidgetKind::Script {
            let count = self
                .tiles
                .values()
                .filter(|tile| tile.def.info.kind == WidgetKind::Script || (!tile.preview && tile.def.info.id.0 == id))
                .count();
            if count > 12 {
                return Err(limit());
            }
        }
        if let Some(old) = self.installed.insert(id.clone(), def.clone()) {
            // Revocation applies to retained frames and in-flight calls as well as future renders.
            if old.info.grants.iter().any(|p| !def.info.grants.contains(p)) {
                for stream in self.streams.values().filter(|s| s.owner == id) {
                    stream.clear();
                }
            }
            self.replace(&id, def);
        }
        self.publish_catalog();
        Ok(())
    }

    pub fn remove(&mut self, id: &str) {
        self.installed.remove(id);
        self.strikes.remove(id);
        self.tiles.retain(|_, tile| tile.preview || tile.def.info.id.0 != id);
        self.streams.retain(|_, stream| {
            if stream.owner == id {
                stream.clear();
                return false;
            }
            true
        });
        self.publish_catalog();
    }

    pub fn restart(&mut self, id: &str) {
        if let Some(def) = self.installed.get(id).cloned() {
            self.strikes.remove(id);
            self.replace(id, def);
            self.publish_catalog();
        }
    }

    fn replace(&mut self, id: &str, def: Arc<Definition>) {
        for (instance, tile) in &mut self.tiles {
            if !tile.preview && tile.def.info.id.0 == id {
                let mut fresh = Tile::new(def.clone(), false, self.streams[instance].tx.clone());
                fresh.suspended = suspended(&self.strikes, id);
                fresh.mount(tile.size, tile.config.take(), &self.ports);
                *tile = fresh;
            }
        }
    }

    pub fn mount(&mut self, instance: &str, id: &str, size: Size, config: Value) -> Result<(), CoreError> {
        let def = self
            .installed
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "widget is not installed"))?;
        self.attach(instance, def, size, config, false)
    }

    /// The builder edits blocks only. A preview never loads a package, runs a script or changes grants.
    pub fn preview(&mut self, instance: &str, raw: &Value, size: Size, config: Value) -> Result<(), CoreError> {
        let mut own = raw.clone();
        let fields = own
            .as_object_mut()
            .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "invalid preview"))?;
        fields.insert("id".into(), Value::from("user.preview"));
        let def = Arc::new(Definition::new(&own, WidgetOrigin::Own, &[], None)?);
        if def.view.is_none() {
            return Err(CoreError::new(ErrorCode::Unsupported, "only blocks can be previewed"));
        }
        self.attach(instance, def, size, config, true)
    }

    fn attach(
        &mut self,
        instance: &str,
        def: Arc<Definition>,
        size: Size,
        config: Value,
        preview: bool,
    ) -> Result<(), CoreError> {
        if preview && self.streams.get(instance).is_some_and(|s| !s.owner.is_empty()) {
            return Err(CoreError::new(
                ErrorCode::Conflict,
                "a preview cannot replace a retained tile",
            ));
        }
        if let Some(tile) = self.tiles.get_mut(instance) {
            if tile.preview != preview {
                return Err(CoreError::new(
                    ErrorCode::Conflict,
                    "preview and tile need separate instances",
                ));
            }
            if Arc::ptr_eq(&tile.def, &def) {
                tile.mount(size, config, &self.ports);
                self.publish_problems();
                return Ok(());
            }
        } else if self.tiles.len() >= 60 {
            return Err(limit());
        }
        if def.info.kind == WidgetKind::Script
            && self
                .tiles
                .iter()
                .filter(|(key, t)| key.as_str() != instance && t.def.info.kind == WidgetKind::Script)
                .count()
                >= 12
        {
            return Err(limit());
        }
        let stream = self.streams.entry(instance.into()).or_default();
        let owner = if preview { "" } else { &def.info.id.0 };
        if stream.owner != owner {
            stream.clear();
            stream.owner = owner.into();
        }
        let suspended = suspended(&self.strikes, owner);
        let mut tile = Tile::new(def, preview, stream.tx.clone());
        tile.suspended = suspended;
        tile.mount(size, config, &self.ports);
        self.tiles.insert(instance.into(), tile);
        self.publish_problems();
        Ok(())
    }

    pub fn unmount(&mut self, instance: &str) {
        if self.tiles.remove(instance).is_some_and(|tile| tile.preview) {
            self.streams.remove(instance);
        }
        self.publish_problems();
    }

    /// Call when the tile leaves the document, even if it was previously unmounted.
    pub fn forget(&mut self, instance: &str) {
        self.unmount(instance);
        self.streams.remove(instance);
    }

    /// References needed by the current frame. A reference is untrusted, even in a block
    /// template. Resolve package files through Installer and only fetch approved art links.
    pub fn pictures(&self, instance: &str) -> impl Iterator<Item = &str> {
        self.tiles
            .get(instance)
            .into_iter()
            .flat_map(|tile| tile.controls.references.iter().map(String::as_str))
    }

    /// Supply only references resolved by the engine from this package through Installer::read_file
    /// or the user's approved art. A picture setting uses the reference "config.<key>".
    pub fn picture(&mut self, instance: &str, reference: String, state: ArtState) {
        if let Some(tile) = self.tiles.get_mut(instance)
            && tile.controls.references.contains(&reference)
            && tile.controls.pictures.get(&reference) != Some(&state)
        {
            tile.controls.pictures.insert(reference, state);
            tile.schedule(self.ports.app.mono_ms());
        }
    }

    pub fn press(&mut self, instance: &str, node: &str) -> Vec<Resolved> {
        self.act(instance, node, false)
    }

    /// Explicit builder action. Ordinary presses on a preview are inert.
    pub fn try_it(&mut self, instance: &str, node: &str) -> Vec<Resolved> {
        self.act(instance, node, true)
    }

    fn act(&mut self, instance: &str, node: &str, trying: bool) -> Vec<Resolved> {
        let Some(tile) = self.tiles.get_mut(instance) else {
            return Vec::new();
        };
        let effects = tile.press(node, trying, &self.ports);
        self.publish_problems();
        effects
    }

    pub fn changed(&mut self, topic: &str) {
        let now = self.ports.app.mono_ms();
        for tile in self.tiles.values_mut() {
            if tile.def.view.is_some() || self.ports.runner.is_some() {
                tile.changed(topic, now);
            }
        }
    }

    /// An absolute monotonic time in milliseconds. Recheck after each event.
    pub fn deadline(&self) -> Option<u64> {
        self.tiles.values().filter_map(Tile::deadline).min()
    }

    pub fn run_due(&mut self) {
        let now = self.ports.app.mono_ms();
        for tile in self.tiles.values_mut() {
            tile.run_due(now, &self.ports);
        }
        self.publish_problems();
    }

    pub fn busy(&self) -> bool {
        self.tiles.values().any(Tile::busy)
    }

    /// Cancellation safe. Wait for one query group or script call. None means there was no work.
    pub async fn step(&mut self) -> Option<Vec<Resolved>> {
        if !self.busy() {
            return None;
        }
        let (id, done) = poll_fn(|cx| {
            for tile in self.tiles.values_mut() {
                if let Poll::Ready(done) = tile.poll(cx, &self.ports) {
                    return Poll::Ready((tile.def.info.id.0.clone(), done));
                }
            }
            Poll::Pending
        })
        .await;
        if done.killed {
            let now = self.ports.app.mono_ms();
            let strikes = self.strikes.entry(id.clone()).or_default();
            strikes.retain(|at| now.saturating_sub(*at) < 60_000);
            strikes.push(now);
            if strikes.len() >= 3 {
                for tile in self
                    .tiles
                    .values_mut()
                    .filter(|tile| tile.def.info.id.0 == id && !tile.preview)
                {
                    tile.stop();
                }
                self.publish_catalog();
            }
        }
        self.publish_problems();
        Some(done.actions)
    }

    fn publish_catalog(&self) {
        let installed: Vec<_> = self
            .installed
            .iter()
            .map(|(id, def)| {
                let mut info = def.info.clone();
                if suspended(&self.strikes, id) {
                    info.state = WidgetState::Suspended {
                        reason: "the script exceeded its limits three times in a minute".into(),
                    };
                }
                info
            })
            .collect();
        self.widgets.send_if_modified(|slice| {
            if slice.installed == installed {
                return false;
            }
            Arc::make_mut(slice).installed = installed;
            true
        });
        self.publish_problems();
    }

    fn publish_problems(&self) {
        let problems: BTreeMap<_, _> = self
            .tiles
            .iter()
            .filter(|(_, tile)| !tile.problems.is_empty())
            .map(|(id, tile)| (id.clone(), tile.problems.clone()))
            .collect();
        self.widgets.send_if_modified(|slice| {
            if slice.problems == problems {
                return false;
            }
            Arc::make_mut(slice).problems = problems;
            true
        });
    }
}

fn suspended(strikes: &BTreeMap<String, Vec<u64>>, id: &str) -> bool {
    strikes.get(id).is_some_and(|times| times.len() >= 3)
}

fn limit() -> CoreError {
    CoreError::new(
        ErrorCode::InvalidInput,
        "at most 60 widgets and 12 scripts can be mounted",
    )
}
