//! The plugins in their folder: which are on, and the source each one becomes while it runs.
//!
//! A program is started with a port, a token and its settings in its environment, and is spoken to like any other
//! server. A script runs in a sandbox of this app, behind the same kind of address. The protocol is `plan/contracts/09-source-plugin.md`.

mod updates;

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher as _, Hasher as _, RandomState};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::{PluginCatalog, PluginChange, PluginOption, PluginState, PluginStatus};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, WidgetId};
use au_contracts::platform::{Secret, Service};
use au_contracts::provider::{MediaProvider as _, SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, TaskHandle};
use au_platform::plugins::{Book, Found, Kind, Manifest, reserve_port, scan};
#[cfg(not(target_os = "android"))]
use au_platform::plugins::{Launch, Process, last_words, listens};
use au_provider_http::HttpPluginProvider;

use super::script::{Plugin, World};
use crate::handlers::sources;
use crate::spine::{EngineCx, PluginHost};

const TOKEN: &str = "token";
/// The first start may have to fetch what the plugin is made of.
#[cfg(not(target_os = "android"))]
const PATIENCE_MS: u64 = 5 * 60_000;
/// How long a new plugin may take to be well.
const WARM_UP_MS: u64 = 2 * 60_000;
/// A script that has something to fetch is asked so often whether it is time.
const REFRESH_MS: u64 = 60 * 60_000;
const REFRESH_AGAIN_MS: u64 = 60_000;
/// How long a plugin that was just ended may still hold its port.
const PORT_WAIT_MS: u64 = 3_000;

pub(super) struct Plugins(Arc<Shared>);

struct Shared {
    folder: PathBuf,
    /// What the plugins themselves keep.
    data: PathBuf,
    #[cfg(not(target_os = "android"))]
    logs: PathBuf,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    found: Vec<Found>,
    copies: BTreeMap<String, updates::Copies>,
    updater: Option<TaskHandle>,
    update_generation: u64,
    book: Book,
    /// Plugin and setting of the secrets that are kept.
    secrets: BTreeSet<(String, String)>,
    runs: BTreeMap<String, Run>,
    stopped: bool,
    /// Counts the starts, so that a run that was replaced cannot speak for its successor.
    starts: u64,
}

struct Run {
    number: u64,
    state: PluginState,
    port: Option<u16>,
    /// Owns the process.
    _task: Option<TaskHandle>,
}

impl PluginHost for Plugins {
    fn catalog<'a>(&'a self, cx: &'a EngineCx, repository: &'a str) -> BoxFut<'a, Result<PluginCatalog, CoreError>> {
        Box::pin(updates::browse(cx, repository))
    }

    fn current_run(&self, id: &str) -> Option<u64> {
        self.0.now().runs.get(id).map(|run| run.number)
    }

    fn stop(&self) {
        let mut now = self.0.now();
        now.stopped = true;
        let runs = std::mem::take(&mut now.runs);
        let updater = now.updater.take();
        drop(now);
        drop((runs, updater));
    }

    fn change<'a>(&'a self, cx: &'a EngineCx, change: PluginChange) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            match change {
                PluginChange::Install { repository, id, digest } => self.install(cx, repository, id, digest).await,
                PluginChange::Toggle { id, on } => self.toggle(cx, &id, on).await,
                PluginChange::Set { id, key, value } => self.set(cx, &id, &key, value).await,
                PluginChange::UpdateAccess { value } => {
                    let store = cx.platform.secrets();
                    let changed = store.get(updates::ACCESS).await.map_or(true, |old| old != value);
                    match value {
                        Some(value) => {
                            let raw = value.expose();
                            if raw.is_empty() || raw.len() > 512 || !raw.bytes().all(|b| b.is_ascii_graphic()) {
                                return Err(CoreError::new(ErrorCode::InvalidInput, "invalid release access token"));
                            }
                            store.set(updates::ACCESS, &value).await?;
                        }
                        None => store.delete(updates::ACCESS).await?,
                    }
                    {
                        let mut now = self.0.now();
                        now.updater = None;
                        if changed {
                            updates::forget_private_check(&self.0.data);
                        }
                    }
                    self.reload(cx).await;
                    Ok(())
                }
                #[cfg(target_os = "android")]
                PluginChange::RemoveFiles { id } => {
                    self.remove_files(cx, &id)?;
                    self.reload(cx).await;
                    Ok(())
                }
                PluginChange::Reload => {
                    self.reload(cx).await;
                    Ok(())
                }
                _ => Err(CoreError::new(ErrorCode::Unsupported, "unknown change of a plugin")),
            }
        })
    }
}

impl Plugins {
    pub(super) fn new(folder: PathBuf, data: PathBuf, #[cfg(not(target_os = "android"))] logs: PathBuf) -> Self {
        Self(Arc::new(Shared {
            folder,
            data,
            #[cfg(not(target_os = "android"))]
            logs,
            now: Mutex::default(),
        }))
    }

    /// Looks into the folder and starts what is on and not running. Also what failed before.
    pub(super) async fn reload(&self, cx: &EngineCx) {
        self.reload_except(cx, None).await;
    }

    // During a catalog install even a previously enabled plugin must wait for verification.
    async fn reload_except(&self, cx: &EngineCx, deferred: Option<&str>) {
        let shared = &self.0;
        if let Err(error) = std::fs::create_dir_all(&shared.folder) {
            tracing::warn!(%error, "there can be no plugin folder");
        }
        let mut found = scan(&shared.folder);
        let store = cx.platform.secrets();
        let access = matches!(store.get(updates::ACCESS).await, Ok(Some(_)));
        cx.slices.sources.update(|slice| slice.plugin_update_access = access);
        let mut secrets = BTreeSet::new();
        for manifest in found.iter().filter_map(|plugin| plugin.manifest.as_ref().ok()) {
            for setting in manifest.settings.iter().filter(|setting| setting.kind == Kind::Secret) {
                if matches!(store.get(&secret_key(&manifest.id, &setting.key)).await, Ok(Some(_))) {
                    secrets.insert((manifest.id.clone(), setting.key.clone()));
                }
            }
        }
        let on: Vec<String> = {
            let mut now = shared.now();
            if now.stopped {
                return;
            }
            let (copies, targets) = updates::prepare(&shared.data, &mut found);
            now.book = Book::load(&shared.folder);
            now.copies = copies;
            now.update_generation = now.update_generation.wrapping_add(1);
            now.updater = updates::watch(cx, shared, now.update_generation, targets);
            now.secrets = secrets;
            let on: Vec<String> = found
                .iter()
                .filter_map(|plugin| plugin.manifest.as_ref().ok())
                .map(|manifest| manifest.id.clone())
                .filter(|id| Some(id.as_str()) != deferred && now.book.0.get(id).is_some_and(|choice| choice.on))
                .collect();
            now.found = found;
            now.runs
                .retain(|id, run| on.contains(id) && !matches!(run.state, PluginState::Failed { .. }));
            on
        };
        for id in &on {
            if !shared.now().runs.contains_key(id) {
                self.start(cx, id);
            }
        }
        shared.publish(cx);
        if let Err(error) = sources::plugin_edit(cx, sources::PluginEdit::Reconcile).await {
            cx.report(&error);
        }
    }

    /// Only the two-file imports under the app's own directory are removable here.
    /// Never follow a supplied path or touch the external folder the user picked.
    #[cfg(target_os = "android")]
    fn remove_files(&self, cx: &EngineCx, id: &str) -> Result<(), CoreError> {
        let shared = &self.0;
        let mut now = shared.now();
        let manifest = now.manifest(id)?;
        if manifest.main.is_none() || now.runs.contains_key(id) || now.book.0.get(id).is_some_and(|c| c.on) {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                "disable the imported plugin first",
            ));
        }
        let folder = shared.folder.join(format!("script-{}", manifest.id));
        if !now.found.iter().any(|found| found.folder == folder && found.id() == id) || folder.is_symlink() {
            return Err(not_there("no such imported script"));
        }
        let failed = |_| CoreError::new(ErrorCode::Internal, "could not remove plugin files");
        let trash = tempfile::tempdir_in(&shared.folder).map_err(failed)?;
        updates::uninstall(&shared.data, id).map_err(failed)?;
        std::fs::rename(&folder, trash.path().join("removed")).map_err(failed)?;
        // Invalidate pending downloads under the same lock as Session::current.
        // Reload starts a new watcher for the remaining installations.
        now.updater = None;
        now.copies.remove(id);
        now.found.retain(|found| found.folder != folder);
        drop(now);
        shared.publish(cx);
        Ok(())
    }

    async fn toggle(&self, cx: &EngineCx, id: &str, on: bool) -> Result<(), CoreError> {
        let shared = &self.0;
        {
            let mut now = shared.now();
            now.manifest(id)?;
            let previous = now.book.0.get(id).is_some_and(|c| c.on);
            now.book.0.entry(id.to_owned()).or_default().on = on;
            if let Err(error) = shared.save(&now) {
                now.book.0.entry(id.to_owned()).or_default().on = previous;
                return Err(error);
            }
            if !on {
                now.runs.remove(id);
            }
        }
        if on {
            self.start(cx, id);
        }
        shared.publish(cx);
        if !on {
            sources::plugin_edit(cx, sources::PluginEdit::Reconcile).await?;
        }
        Ok(())
    }

    async fn set(&self, cx: &EngineCx, id: &str, key: &str, value: Option<Secret>) -> Result<(), CoreError> {
        let shared = &self.0;
        let setting = {
            let now = shared.now();
            let manifest = now.manifest(id)?;
            let setting = manifest.settings.iter().find(|setting| setting.key == key);
            setting.cloned().ok_or_else(|| not_there("no such setting"))?
        };
        if value.as_ref().is_some_and(|value| !setting.takes(value.expose())) {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                "the setting cannot have this value",
            ));
        }
        if setting.kind == Kind::Secret {
            let store = cx.platform.secrets();
            let name = secret_key(id, key);
            if value.is_some() {
                // Reserve even a disabled manual plugin's ID before storing its first secret.
                let mut now = shared.now();
                now.book.0.entry(id.to_owned()).or_default();
                shared.save(&now)?;
            }
            match &value {
                Some(value) => store.set(&name, value).await?,
                None => store.delete(&name).await?,
            }
            let mut now = shared.now();
            let place = (id.to_owned(), key.to_owned());
            if value.is_some() {
                now.secrets.insert(place);
            } else {
                now.secrets.remove(&place);
            }
        } else {
            let mut now = shared.now();
            let values = &mut now.book.0.entry(id.to_owned()).or_default().values;
            match value {
                Some(value) => values.insert(key.to_owned(), value.expose().to_owned()),
                None => values.remove(key),
            };
            shared.save(&now)?;
        }
        let on = shared.now().book.0.get(id).is_some_and(|choice| choice.on);
        if on {
            self.start(cx, id);
        }
        shared.publish(cx);
        Ok(())
    }

    /// Ends the run there may be, and begins another one.
    fn start(&self, cx: &EngineCx, id: &str) {
        let mut now = self.0.now();
        if now.stopped || !now.book.0.get(id).is_some_and(|choice| choice.on) {
            return;
        }
        let Ok(manifest) = now.manifest(id) else { return };
        let manifest = manifest.clone();
        let Some(folder) = now
            .found
            .iter()
            .find(|plugin| plugin.id() == id)
            .map(|plugin| plugin.folder.clone())
        else {
            return;
        };
        now.starts += 1;
        let number = now.starts;
        now.runs.remove(id);
        let job = Job {
            shared: self.0.clone(),
            cx: cx.clone(),
            copies: now.copies.get(id).cloned().unwrap_or_default(),
            manifest,
            folder,
            number,
        };
        now.runs.insert(
            id.to_owned(),
            Run {
                number,
                state: PluginState::Starting,
                port: None,
                _task: Some(cx.rt.spawn("plugin", Box::pin(job.run()))),
            },
        );
    }
}

impl Shared {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, now: &Now) -> Result<(), CoreError> {
        now.book.save(&self.folder).map_err(|error| {
            tracing::warn!(%error, "the choices for plugins cannot be saved");
            CoreError::new(ErrorCode::Internal, "the choices for plugins cannot be saved")
        })
    }

    fn publish(&self, cx: &EngineCx) {
        let plugins: Vec<PluginStatus> = {
            let now = self.now();
            now.found.iter().map(|plugin| now.status(plugin)).collect()
        };
        cx.slices.sources.update(|slice| {
            slice.plugins = plugins;
            slice.plugin_folder = Some(self.folder.to_string_lossy().into_owned());
        });
    }
}

impl Now {
    fn manifest(&self, id: &str) -> Result<&Manifest, CoreError> {
        let found = self.found.iter().find(|plugin| plugin.id() == id);
        found
            .and_then(|plugin| plugin.manifest.as_ref().ok())
            .ok_or_else(|| not_there("no such plugin"))
    }

    fn status(&self, plugin: &Found) -> PluginStatus {
        let id = plugin.id();
        let manifest = match &plugin.manifest {
            Ok(manifest) => manifest,
            Err(message) => {
                return PluginStatus {
                    name: id.clone(),
                    id,
                    description: String::new(),
                    version: String::new(),
                    author: String::new(),
                    icon: String::new(),
                    on: false,
                    state: PluginState::Failed {
                        message: message.clone(),
                    },
                    page: None,
                    reaches: None,
                    options: Vec::new(),
                };
            }
        };
        let choice = self.book.0.get(&id).cloned().unwrap_or_default();
        let run = self.runs.get(&id);
        let state = run.map(|run| run.state.clone()).unwrap_or_default();
        let page = run
            .filter(|run| run.state == PluginState::Running)
            .and_then(|run| Some(format!("{}{}", address(run.port?), manifest.page.as_deref()?)));
        let options = manifest.settings.iter().map(|setting| {
            let secret = setting.kind == Kind::Secret;
            let value = choice.values.get(&setting.key);
            PluginOption {
                key: setting.key.clone(),
                label: setting.label.clone(),
                help: setting.help.clone(),
                kind: setting.option_kind(),
                kept: if secret {
                    self.secrets.contains(&(id.clone(), setting.key.clone()))
                } else {
                    value.is_some()
                },
                value: if secret {
                    String::new()
                } else {
                    value.unwrap_or(&setting.default).clone()
                },
            }
        });
        PluginStatus {
            name: manifest.name.clone(),
            description: manifest.description.clone(),
            version: manifest.version.clone(),
            author: manifest.author.clone(),
            icon: manifest.icon.clone(),
            on: choice.on,
            state,
            page,
            reaches: manifest.main.is_some().then(|| manifest.hosts.clone()),
            options: options.collect(),
            id,
        }
    }
}

/// One run of one plugin.
struct Job {
    shared: Arc<Shared>,
    cx: EngineCx,
    copies: updates::Copies,
    manifest: Manifest,
    folder: PathBuf,
    number: u64,
}

impl Job {
    async fn run(self) {
        if let Err(message) = self.live().await {
            tracing::warn!(plugin = %self.manifest.id, %message, "a plugin has ended");
            self.tell(PluginState::Failed { message });
        }
    }

    /// Comes back only when something is wrong. The process or the script ends with this future.
    async fn live(&self) -> Result<(), String> {
        match &self.manifest.main {
            Some(main) => self.live_script(main).await,
            #[cfg(not(target_os = "android"))]
            None => self.live_program().await,
            #[cfg(target_os = "android")]
            None => Err("Android supports script plugins only".into()),
        }
    }

    async fn live_script(&self, main: &str) -> Result<(), String> {
        let id = &self.manifest.id;
        let said = |error: CoreError| error.message;
        let token = self.token().await.map_err(said)?;
        let settings = self.settings().await.map_err(said)?;
        let (port, socket) = self.reserve_address().await.map_err(|error| error.to_string())?;
        socket.set_nonblocking(true).map_err(|error| error.to_string())?;
        let listener = tokio::net::TcpListener::from_std(socket).map_err(|error| error.to_string())?;
        let net = self.cx.net().map_err(said)?;
        let load = |manifest: &Manifest, source: String| {
            let world = World {
                id: id.clone(),
                me: serde_json::json!({
                    "id": id,
                    "name": manifest.name,
                    "version": manifest.version,
                    "settings": serde_json::from_str::<serde_json::Value>(&settings).unwrap_or_default(),
                    "address": address(port),
                }),
                hosts: manifest.hosts.clone(),
                service: Service::Widget(WidgetId(format!("plugin.{id}"))),
                net: net.clone(),
                rt: self.cx.rt.clone(),
                tokio: tokio::runtime::Handle::current(),
                secrets: self.cx.platform.secrets(),
                data: self.shared.data.join(id),
                written: Mutex::default(),
                remembered: Mutex::default(),
            };
            Plugin::load(world, source, token.expose().to_owned())
        };
        let mut updated = None;
        if let Some(pending) = &self.copies.pending
            && updates::enabled(&self.cx.slices.settings.get())
        {
            match load(&pending.script.manifest, pending.script.main.clone()).await {
                Ok(plugin) if self.activate(pending) => updated = Some(plugin),
                Ok(_) => {}
                Err(_) => self.reject(pending),
            }
        }
        let plugin = match updated {
            Some(plugin) => plugin,
            None => {
                let source = match &self.copies.active {
                    Some(script) => script.main.clone(),
                    None => {
                        std::fs::read_to_string(self.folder.join(main)).map_err(|error| format!("{main}: {error}"))?
                    }
                };
                load(&self.manifest, source).await?
            }
        };
        let _server = self
            .cx
            .rt
            .spawn("plugin server", Box::pin(plugin.clone().serve(listener)));
        self.listening(port);
        let fetching = async {
            let mut visited = false;
            loop {
                let again = match plugin.refresh().await {
                    Ok(()) => {
                        // It may be able to do more now, and the source has to hear of it.
                        if visited && let Err(error) = self.connect(port, token.clone()).await {
                            self.cx.report(&error);
                        }
                        REFRESH_MS
                    }
                    Err(message) => {
                        tracing::warn!(plugin = %id, %message, "a plugin could not fetch its songs");
                        REFRESH_AGAIN_MS
                    }
                };
                visited = tokio::select! {
                    () = self.cx.rt.sleep_ms(again) => false,
                    () = plugin.visited.notified() => true,
                };
            }
        };
        let beginning = async {
            self.warm_up(port, &token, || true).await;
            self.connect(port, token.clone()).await.map_err(said)?;
            self.tell(PluginState::Running);
            std::future::pending::<Result<(), String>>().await
        };
        tokio::select! {
            () = fetching => Ok(()),
            ended = beginning => ended,
        }
    }

    #[cfg(not(target_os = "android"))]
    async fn live_program(&self) -> Result<(), String> {
        let id = &self.manifest.id;
        let said = |error: CoreError| error.message;
        let token = self.token().await.map_err(said)?;
        let settings = self.settings().await.map_err(said)?;
        let (port, socket) = self.reserve_address().await.map_err(|error| error.to_string())?;
        let log = self.shared.logs.join(format!("{id}.log"));
        // External programs bind their own listener after launch.
        drop(socket);
        let mut process = Process::start(&Launch {
            folder: &self.folder,
            run: &self.manifest.run,
            port,
            token: token.expose(),
            data: &self.shared.data.join(id),
            settings: &settings,
            log: &log,
        })
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => {
                format!(
                    "{} is not installed",
                    self.manifest.run.first().map_or("", String::as_str)
                )
            }
            _ => error.to_string(),
        })?;
        let ended = || last_words(&log).unwrap_or_else(|| "it ended without a word".into());
        let begun = self.cx.rt.mono_ms();
        while !listens(port) {
            if !process.running() {
                return Err(ended());
            }
            if self.cx.rt.mono_ms().saturating_sub(begun) > PATIENCE_MS {
                return Err("it does not answer".into());
            }
            self.cx.rt.sleep_ms(150).await;
        }
        self.listening(port);
        self.warm_up(port, &token, || process.running()).await;
        self.connect(port, token).await.map_err(said)?;
        self.tell(PluginState::Running);
        while process.running() {
            self.cx.rt.sleep_ms(1_000).await;
        }
        Err(ended())
    }

    /// Some fetch a whole catalogue when they are new. A source that is not ready would count as broken, so it
    /// becomes one when it says that it is well, or when it needs the user.
    async fn warm_up(&self, port: u16, token: &Secret, mut running: impl FnMut() -> bool) {
        let Ok(net) = self.cx.net() else { return };
        let config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::HttpPlugin,
            name: self.manifest.name.clone(),
            enabled: true,
            priority: 0,
            base_url: Some(address(port)),
            username: None,
            options: serde_json::Value::Null,
        };
        let begun = self.cx.rt.mono_ms();
        while running() && self.cx.rt.mono_ms().saturating_sub(begun) < WARM_UP_MS {
            let (net, rt) = (net.clone(), self.cx.rt.clone());
            let health = async {
                let plugin = HttpPluginProvider::connect(config.clone(), Some(token.clone()), net, rt).await?;
                plugin.health().await
            };
            match health.await {
                Err(error) if error.code != ErrorCode::Unauthorized => {}
                _ => return,
            }
            self.cx.rt.sleep_ms(1_500).await;
        }
    }

    fn listening(&self, port: u16) {
        let mut now = self.shared.now();
        let run = now.runs.get_mut(&self.manifest.id);
        if let Some(run) = run.filter(|run| run.number == self.number) {
            run.port = Some(port);
        }
    }

    fn tell(&self, state: PluginState) {
        {
            let mut now = self.shared.now();
            let Some(run) = now
                .runs
                .get_mut(&self.manifest.id)
                .filter(|run| run.number == self.number)
            else {
                return;
            };
            run.state = state;
        }
        self.shared.publish(&self.cx);
    }

    /// Only who knows it can ask the plugin for anything, so that no page in a browser can.
    async fn token(&self) -> Result<Secret, CoreError> {
        let store = self.cx.platform.secrets();
        let key = secret_key(&self.manifest.id, TOKEN);
        if let Some(token) = store.get(&key).await? {
            return Ok(token);
        }
        // The keys of a `RandomState` come from the system, and its hash gives none of them away.
        let part = |_| format!("{:016x}", RandomState::new().build_hasher().finish());
        let token = Secret::new((0..4).map(part).collect::<String>());
        store.set(&key, &token).await?;
        Ok(token)
    }

    async fn settings(&self) -> Result<String, CoreError> {
        let id = &self.manifest.id;
        let choice = self.shared.now().book.0.get(id).cloned().unwrap_or_default();
        let mut values = BTreeMap::new();
        for setting in &self.manifest.settings {
            let value = if setting.kind == Kind::Secret {
                let kept = self.cx.platform.secrets().get(&secret_key(id, &setting.key)).await?;
                kept.map(|value| value.expose().to_owned())
            } else {
                choice.values.get(&setting.key).cloned()
            };
            values.insert(setting.key.clone(), value.unwrap_or_else(|| setting.default.clone()));
        }
        serde_json::to_string(&values).map_err(|_| CoreError::new(ErrorCode::Internal, "settings without a text"))
    }

    /// The one of last time if possible: at another address the source would have to be read anew.
    async fn reserve_address(&self) -> std::io::Result<(u16, std::net::TcpListener)> {
        let id = &self.manifest.id;
        let wanted = self.shared.now().book.0.get(id).and_then(|choice| choice.port);
        let begun = self.cx.rt.mono_ms();
        let (port, socket) = loop {
            let socket = reserve_port(wanted)?;
            let port = socket.local_addr()?.port();
            if wanted.is_none_or(|wanted| wanted == port) || self.cx.rt.mono_ms().saturating_sub(begun) > PORT_WAIT_MS {
                break (port, socket);
            }
            drop(socket);
            self.cx.rt.sleep_ms(100).await;
        };
        if wanted != Some(port) {
            let mut now = self.shared.now();
            now.book.0.entry(id.clone()).or_default().port = Some(port);
            let _ = self.shared.save(&now);
        }
        Ok((port, socket))
    }

    async fn connect(&self, port: u16, token: Secret) -> Result<(), CoreError> {
        sources::plugin_edit(
            &self.cx,
            sources::PluginEdit::Connect {
                id: self.manifest.id.clone(),
                run: self.number,
                name: self.manifest.name.clone(),
                base: address(port),
                token,
            },
        )
        .await
    }
}

fn address(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn secret_key(plugin: &str, key: &str) -> String {
    format!("plugin:{plugin}:{key}")
}

fn not_there(message: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, message)
}
