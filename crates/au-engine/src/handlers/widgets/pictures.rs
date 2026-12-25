//! A rendered string can name an installer file, never an arbitrary path or a computed URL.
//! Only literal reviewed links and picture settings chosen by the user may leave the package.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::home::{ArtProblem, ArtRef, ArtState};
use au_contracts::rt::TaskHandle;
use au_widgets::host::WidgetHost;
use au_widgets::install::sha256_hex;
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::packages;
use crate::spine::EngineCx;

#[derive(Clone)]
pub(super) struct Update {
    pub instance: String,
    reference: String,
    token: Arc<()>,
    state: ArtState,
}

#[derive(Default)]
pub(super) struct Pictures {
    raw: Arc<Value>,
    config: Value,
    watching: BTreeMap<String, (Arc<()>, TaskHandle)>,
}

impl Pictures {
    pub fn new(raw: Arc<Value>, config: Value) -> Self {
        Self {
            raw,
            config,
            watching: BTreeMap::new(),
        }
    }

    pub fn replace(&mut self, raw: Arc<Value>) {
        self.raw = raw;
        self.watching.clear();
    }

    pub fn receive(&self, host: &mut WidgetHost, update: Update) {
        if self
            .watching
            .get(&update.reference)
            .is_some_and(|(token, _)| Arc::ptr_eq(token, &update.token))
        {
            host.picture(&update.instance, update.reference, update.state);
        }
    }

    pub fn sync(
        &mut self,
        cx: &EngineCx,
        instance: &str,
        widget: Option<&str>,
        host: &WidgetHost,
        tx: &mpsc::UnboundedSender<Update>,
    ) {
        self.watching
            .retain(|name, _| host.pictures(instance).any(|r| r == name));
        for reference in host.pictures(instance) {
            if self.watching.contains_key(reference) {
                continue;
            }
            let Some(source) = self.source(widget, reference) else {
                continue;
            };
            let token = Arc::new(());
            let mut update = Update {
                instance: instance.into(),
                reference: reference.into(),
                token: token.clone(),
                state: missing(),
            };
            let own = cx.clone();
            let tx = tx.clone();
            let task = cx.spawn(async move {
                let Some(art) = source.resolve(&own).await else {
                    let _ = tx.send(update);
                    return;
                };
                let mut events = own.watch_widget_art(&art);
                loop {
                    update.state = events.borrow_and_update().clone();
                    if tx.send(update.clone()).is_err() || events.changed().await.is_err() {
                        break;
                    }
                }
            });
            self.watching.insert(reference.into(), (token, task));
        }
    }

    fn source(&self, widget: Option<&str>, reference: &str) -> Option<Source> {
        let mut name = reference;
        let mut setting = false;
        if let Some(key) = reference.strip_prefix("config.") {
            let field = self.raw["settings"]
                .as_array()?
                .iter()
                .find(|s| s["kind"] == "picture" && s["key"] == key)?;
            if let Some(value) = self.config.get(key) {
                if let Ok(art) = serde_json::from_value::<ArtRef>(value.clone()) {
                    return Some(Source::Chosen(art));
                }
                name = value.as_str()?;
                if name.starts_with('/') || name.as_bytes().get(1) == Some(&b':') {
                    return Some(Source::Chosen(ArtRef::File { path: name.into() }));
                }
            } else {
                name = field["default"].as_str()?;
            }
            setting = true;
        }
        if name.starts_with("https://") || name.starts_with("http://") {
            return (setting || declared(&self.raw, name)).then(|| {
                Source::Chosen(ArtRef::Link {
                    url: name.into(),
                    fallback: "dawn-relay".into(),
                })
            });
        }
        Some(Source::Package(widget?.into(), name.into()))
    }
}

fn declared(value: &Value, url: &str) -> bool {
    match value {
        Value::Object(fields) => {
            fields.get("art").and_then(Value::as_str) == Some(url) || fields.values().any(|item| declared(item, url))
        }
        Value::Array(values) => values.iter().any(|item| declared(item, url)),
        _ => false,
    }
}

enum Source {
    Chosen(ArtRef),
    Package(String, String),
}

impl Source {
    async fn resolve(self, cx: &EngineCx) -> Option<ArtRef> {
        match self {
            Self::Chosen(art) => Some(art),
            Self::Package(id, relative) => {
                let bytes = packages::installer(cx).read_file(&id, &relative).await.ok()?;
                let path = format!("{}/widget-art/{}", cx.platform.dirs().cache, sha256_hex(&bytes));
                cx.files.write(&path, bytes).await.ok()?;
                Some(ArtRef::File { path })
            }
        }
    }
}

fn missing() -> ArtState {
    ArtState::Fallback {
        id: "dawn-relay".into(),
        reason: ArtProblem::NotFound,
    }
}

// A synchronous AppData lookup can come back for the state of a load it started earlier.
#[derive(Default)]
struct Recent(Mutex<Vec<Lookup>>);

type Lookup = (ArtRef, watch::Receiver<ArtState>);

impl EngineCx {
    pub(super) fn widget_art(&self, art: &ArtRef) -> ArtState {
        let recent = self.state::<Recent>();
        let mut entries = recent.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, rx)) = entries.iter().find(|(key, _)| key == art) {
            return rx.borrow().clone();
        }
        let rx = self.watch_widget_art(art);
        let state = rx.borrow().clone();
        if entries.len() == 60 {
            entries.remove(0);
        }
        entries.push((art.clone(), rx));
        state
    }

    fn watch_widget_art(&self, art: &ArtRef) -> watch::Receiver<ArtState> {
        match art {
            ArtRef::Builtin { id } => watch::channel(ArtState::Loading { fallback: id.clone() }).1,
            ArtRef::Cover => {
                let (tx, rx) = watch::channel(missing());
                let own = self.clone();
                let mut playback = self.slices.playback.watch();
                self.spawn(async move {
                    let mut last = None;
                    loop {
                        let id = playback
                            .borrow_and_update()
                            .track
                            .as_ref()
                            .and_then(|track| track.cover);
                        if last != Some(id) {
                            last = Some(id);
                            let state = match id {
                                Some(id) => own.widget_cover(id).await.unwrap_or_else(|_| missing()),
                                None => missing(),
                            };
                            if tx.send(state).is_err() {
                                break;
                            }
                        }
                        tokio::select! {
                            () = tx.closed() => break,
                            result = playback.changed() => if result.is_err() { break },
                        }
                    }
                })
                .detach();
                rx
            }
            _ => match self.art_loader() {
                Some(loader) => loader.load(art, 1024),
                None => watch::channel(missing()).1,
            },
        }
    }
}
