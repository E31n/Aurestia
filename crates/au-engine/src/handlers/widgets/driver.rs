//! All host mutations, including delivery of async results, happen on this one task.

use std::collections::BTreeMap;
use std::future::pending;
use std::pin::pin;
use std::sync::Arc;

use au_contracts::engine::{WidgetIntent, WidgetsSlice};
use au_contracts::error::CoreError;
use au_contracts::home::{HomeDoc, Size, Tile};
use au_contracts::rt::BoxFut;
use au_contracts::widget::{WidgetFrame, WidgetInfo, WidgetState};
use au_widgets::host::{Storage, WidgetHost};
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::data::Data;
use super::packages::{self, Package};
use super::pictures::{Pictures, Update};
use super::{Change, Command};
use crate::spine::{EngineCx, Hold, unfilled};

const DAY: i64 = 86_400_000;

struct Instance {
    widget: Option<String>,
    frames: watch::Receiver<Arc<WidgetFrame>>,
    published: u64,
    mounted: bool,
    clock: bool,
    pictures: Pictures,
}

struct Driver {
    host: WidgetHost,
    widgets: watch::Receiver<Arc<WidgetsSlice>>,
    broken: BTreeMap<String, WidgetInfo>,
    instances: BTreeMap<String, Instance>,
    manifests: BTreeMap<String, Arc<Value>>,
    document: Arc<HomeDoc>,
    updates: mpsc::UnboundedSender<Update>,
}

fn tiles(doc: &HomeDoc) -> impl Iterator<Item = &Tile> {
    doc.layouts.landscape.tiles.iter().chain(&doc.layouts.portrait.tiles)
}

impl Driver {
    fn register(&mut self, info: WidgetInfo, package: Package) -> Result<(), CoreError> {
        let Package { raw, main } = package;
        self.host.register(&raw, info.origin, &info.grants, main)?;
        let id = info.id.0;
        self.broken.remove(&id);
        let raw = Arc::new(raw);
        let clock = au_widgets::blocks::uses(&raw).contains("system");
        for instance in self
            .instances
            .values_mut()
            .filter(|item| item.widget.as_ref() == Some(&id))
        {
            instance.clock = clock;
            instance.pictures.replace(raw.clone());
        }
        self.manifests.insert(id, raw);
        Ok(())
    }

    fn forget(&mut self, cx: &EngineCx, key: &str) {
        self.host.forget(key);
        self.instances.remove(key);
        cx.frames.remove(key);
    }

    fn document(&mut self, cx: &EngineCx, next: Arc<HomeDoc>) {
        if self.document == next {
            return;
        }
        let previous = std::mem::replace(&mut self.document, next.clone());
        for tile in tiles(&previous) {
            if !tiles(&next).any(|t| t.id == tile.id && t.widget == tile.widget)
                && self
                    .instances
                    .get(&tile.id)
                    .is_some_and(|item| item.widget.as_ref() == Some(&tile.widget))
            {
                self.forget(cx, &tile.id);
            }
        }
    }

    fn first(&mut self, cx: &EngineCx, doc: Arc<HomeDoc>) {
        self.document(cx, doc.clone());
        // Both orientations need a first frame. Release each immediately, including any pending
        // lists, until the screen supplies the actual size of the visible layout.
        for tile in tiles(&doc) {
            if tile.hidden || tile.widget.contains('.') || self.instances.contains_key(&tile.id) {
                continue;
            }
            let size = Size {
                w: tile.rect.w,
                h: tile.rect.h,
            };
            if self
                .host
                .mount(&tile.id, &tile.widget, size, tile.config.clone())
                .is_ok()
            {
                self.host.unmount(&tile.id);
                self.instances.insert(
                    tile.id.clone(),
                    Instance {
                        widget: Some(tile.widget.clone()),
                        frames: self.host.frame(&tile.id),
                        published: 0,
                        mounted: false,
                        clock: false,
                        pictures: Pictures::default(),
                    },
                );
            }
        }
    }

    fn command(&mut self, cx: &EngineCx, change: Change) -> Result<(), CoreError> {
        match change {
            Change::First(doc) => self.first(cx, doc),
            Change::Review(review) => self.host.show_review(review.map(|r| *r)),
            Change::Register(info, package) => self.register(*info, package)?,
            Change::Remove(id) => {
                if self.broken.remove(&id).is_some() {
                    self.widgets.mark_changed();
                }
                self.manifests.remove(&id);
                self.host.remove(&id);
                self.instances.retain(|key, item| {
                    if item.widget.as_ref() == Some(&id) {
                        cx.frames.remove(key);
                        return false;
                    }
                    true
                });
            }
            Change::Intent(intent) => match intent {
                WidgetIntent::Mount {
                    instance,
                    id,
                    width,
                    height,
                    config,
                } => {
                    self.host
                        .mount(&instance, &id.0, Size { w: width, h: height }, config.clone())?;
                    self.instances.insert(
                        instance.clone(),
                        Instance {
                            frames: self.host.frame(&instance),
                            published: 0,
                            mounted: true,
                            clock: au_widgets::blocks::uses(&self.manifests[&id.0]).contains("system"),
                            pictures: Pictures::new(self.manifests[&id.0].clone(), config),
                            widget: Some(id.0),
                        },
                    );
                }
                WidgetIntent::Preview {
                    instance,
                    manifest,
                    width,
                    height,
                    config,
                } => {
                    self.host
                        .preview(&instance, &manifest, Size { w: width, h: height }, config.clone())?;
                    self.instances.insert(
                        instance.clone(),
                        Instance {
                            frames: self.host.frame(&instance),
                            published: 0,
                            mounted: true,
                            clock: au_widgets::blocks::uses(&manifest).contains("system"),
                            pictures: Pictures::new(Arc::new(manifest), config),
                            widget: None,
                        },
                    );
                }
                WidgetIntent::Unmount { instance } => {
                    if let Some(item) = self.instances.get_mut(&instance) {
                        if item.widget.is_none() {
                            self.forget(cx, &instance);
                        } else {
                            item.mounted = false;
                            item.pictures = Pictures::default();
                            self.host.unmount(&instance);
                        }
                    }
                }
                WidgetIntent::Press { instance, node } => {
                    for effect in self.host.press(&instance, &node) {
                        cx.widget_effect(effect);
                    }
                }
                _ => return unfilled(),
            },
        }
        Ok(())
    }

    fn publish(&mut self, cx: &EngineCx) {
        for (key, item) in &mut self.instances {
            let frame = item.frames.borrow_and_update();
            if frame.revision != item.published {
                item.published = frame.revision;
                cx.frames.set(key, (**frame).clone());
            }
            if item.mounted {
                item.pictures
                    .sync(cx, key, item.widget.as_deref(), &self.host, &self.updates);
            }
        }
        if self.widgets.has_changed().unwrap_or(false) {
            let mut next = (**self.widgets.borrow_and_update()).clone();
            next.installed.extend(self.broken.values().cloned());
            cx.slices.widgets.set(next);
        }
    }

    fn changed(&mut self, topics: &[&str]) {
        for topic in topics {
            self.host.changed(topic);
        }
    }
}

pub(super) async fn run(cx: EngineCx, mut commands: mpsc::UnboundedReceiver<Command>, hold: Hold) {
    let data = Data::shared(&cx);
    let mut slices = cx.slices.watch();
    let mut revision = slices.library.borrow().revision;
    let storage = Storage::new(cx.files.clone(), cx.platform.dirs());
    let host =
        WidgetHost::new(data.clone(), cx.net().ok().cloned(), storage).with_runner(au_widgets::runtime::runner());
    let (updates, mut results) = mpsc::unbounded_channel();
    let mut driver = Driver {
        widgets: host.widgets(),
        host,
        broken: BTreeMap::new(),
        instances: BTreeMap::new(),
        manifests: BTreeMap::new(),
        document: slices.home.borrow().doc.clone(),
        updates,
    };
    let source = packages::installer(&cx);
    match source.list().await {
        Ok(installed) => {
            for mut info in installed {
                let result = match packages::read(&source, &info.id.0).await {
                    Ok(package) => driver.register(info.clone(), package),
                    Err(error) => Err(error),
                };
                if result.is_err() {
                    info.state = WidgetState::Broken {
                        reason: "invalid widget package".into(),
                    };
                    driver.broken.insert(info.id.0.clone(), info);
                    driver.widgets.mark_changed();
                }
            }
        }
        Err(error) => cx.report(&error),
    }
    driver.publish(&cx);
    drop(hold);

    let mut stopping = pin!(cx.stopping());
    let mut stats = cx.db().is_ok().then(|| data.refresh());
    let mut day = data.local_ms().div_euclid(DAY);
    let mut second = data.local_ms().div_euclid(1000);
    loop {
        let active = driver.instances.values().any(|item| item.mounted);
        let clock = driver.instances.values().any(|item| item.mounted && item.clock);
        let local = data.local_ms();
        if clock && second != local.div_euclid(1000) {
            second = local.div_euclid(1000);
            driver.host.changed("system");
        }
        if active && day != local.div_euclid(DAY) {
            day = local.div_euclid(DAY);
            driver.changed(&["library", "stats"]);
            stats = cx.db().is_ok().then(|| data.refresh());
        }
        let tick = active.then(|| {
            let delay = if clock {
                1000 - local.rem_euclid(1000)
            } else {
                data.until_midnight()
            };
            cx.rt.mono_ms().saturating_add(delay as u64)
        });
        let deadline = driver.host.deadline().into_iter().chain(tick).min();
        let busy = driver.host.busy();
        tokio::select! {
            () = &mut stopping => break,
            Some(command) = commands.recv() => {
                let result = driver.command(&cx, command.change);
                driver.publish(&cx);
                let _ = command.reply.send(result);
            }
            Some(update) = results.recv() => {
                if let Some(item) = driver.instances.get(&update.instance) {
                    item.pictures.receive(&mut driver.host, update);
                }
            }
            () = due(&cx, deadline) => {
                driver.host.run_due();
                driver.publish(&cx);
            }
            Some(effects) = driver.host.step(), if busy => {
                for effect in effects {
                    cx.widget_effect(effect);
                }
                driver.publish(&cx);
            }
            changed = progress(&mut stats) => {
                stats = None;
                if changed {
                    driver.host.changed("stats");
                }
            }
            Ok(()) = slices.home.changed() => {
                let doc = slices.home.borrow_and_update().doc.clone();
                driver.document(&cx, doc);
                driver.publish(&cx);
            }
            Ok(()) = slices.library.changed() => {
                let next = slices.library.borrow_and_update().revision;
                if revision != next && cx.db().is_ok() {
                    revision = next;
                    stats = Some(data.refresh());
                }
                driver.host.changed("library");
            }
            Ok(()) = slices.playback.changed(), if active => driver.changed(&["playing", "lyrics", "sound"]),
            Ok(()) = slices.sources.changed(), if active => driver.changed(&["sources", "playing"]),
            Ok(()) = slices.queue.changed(), if active => driver.changed(&["queue", "sound"]),
            Ok(()) = slices.lyrics.changed(), if active => driver.host.changed("lyrics"),
            Ok(()) = slices.downloads.changed(), if active => driver.host.changed("downloads"),
            Ok(()) = slices.sound.changed(), if active => driver.host.changed("sound"),
            Ok(()) = slices.system.changed(), if active => driver.host.changed("system"),
            Ok(()) = slices.theme.changed(), if active => driver.host.changed("theme"),
        }
    }
}

async fn progress(query: &mut Option<BoxFut<'static, bool>>) -> bool {
    match query {
        Some(future) => future.await,
        None => pending().await,
    }
}

async fn due(cx: &EngineCx, deadline: Option<u64>) {
    match deadline {
        Some(at) => cx.rt.sleep_ms(at.saturating_sub(cx.rt.mono_ms())).await,
        None => pending().await,
    }
}
