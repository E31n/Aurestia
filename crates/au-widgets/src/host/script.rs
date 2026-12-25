//! The runner gets JSON and three bounded host calls. Only a press can return actions.

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Action;
use au_contracts::ids::WidgetId;
use au_contracts::platform::{Dirs, Files, Service};
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};
use au_contracts::widget::Permission;
use au_net::http::{Headers, Net, Request, Retry};
use serde_json::Value;
use tokio::sync::Mutex;
use url::Url;

use crate::catalog::AppData;
use crate::install::storage_dir;

const MAX_RESPONSE: u64 = 256 * 1024;
const MAX_STORAGE: usize = 64 * 1024;

/// WGT-02 supplies a worker-backed implementation. Each load creates a private instance.
/// Report time, fuel, stack and memory kills as Killed, including failures during load.
pub trait ScriptRunner: MaybeSend + MaybeSync {
    fn load(&self, main: &str) -> Result<Box<dyn Script>, ScriptError>;
}

pub trait Script: MaybeSend {
    fn render<'a>(&'a mut self, ctx: &'a RenderCtx) -> BoxFut<'a, Result<Value, ScriptError>>;
    fn press<'a>(&'a mut self, id: &'a str, ctx: &'a RenderCtx) -> BoxFut<'a, Result<Vec<Action>, ScriptError>>;
}

#[derive(Debug)]
pub enum ScriptError {
    Killed,
    /// An author diagnostic with no private host information.
    Failed(String),
}

/// One store per host. Keys are JSON fields, never path components. Serialize read/modify/write
/// across instances so concurrent tiles cannot overwrite each other's changes or evade the quota.
pub struct Storage {
    files: Arc<dyn Files>,
    dirs: Dirs,
    write: Mutex<()>,
}

impl Storage {
    pub fn new(files: Arc<dyn Files>, dirs: Dirs) -> Self {
        Self {
            files,
            dirs,
            write: Mutex::new(()),
        }
    }

    async fn load(&self, path: &str) -> Result<BTreeMap<String, Value>, CoreError> {
        match self.files.read(path).await {
            Ok(bytes) if bytes.len() <= MAX_STORAGE => {
                serde_json::from_slice(&bytes).map_err(|_| CoreError::new(ErrorCode::Corrupt, "invalid widget storage"))
            }
            Ok(_) => Err(full()),
            Err(error) if error.code == ErrorCode::NotFound => Ok(BTreeMap::new()),
            Err(error) => Err(CoreError::new(error.code, "cannot read widget storage")),
        }
    }
}

fn full() -> CoreError {
    CoreError::new(ErrorCode::StorageFull, "widget storage is limited to 64 KiB")
}

fn denied() -> CoreError {
    CoreError::new(ErrorCode::PermissionDenied, "the widget cannot do that")
}

#[derive(Clone)]
pub(super) struct Ports {
    pub app: Arc<dyn AppData>,
    pub runner: Option<Arc<dyn ScriptRunner>>,
    pub net: Option<Arc<Net>>,
    pub storage: Arc<Storage>,
    pub next_get: Arc<Mutex<BTreeMap<String, u64>>>,
}

/// Only values() crosses into guest code. The runner bridges the other calls as promises.
/// Neither files, response headers, nor diagnostic details of network failures cross the boundary.
pub struct RenderCtx {
    pub(super) values: Value,
    pub(super) ports: Arc<Ports>,
    pub(super) id: WidgetId,
    pub(super) grants: Vec<Permission>,
}

impl RenderCtx {
    pub fn values(&self) -> &Value {
        &self.values
    }

    pub async fn get(&self, address: &str, headers: Headers) -> Result<Vec<u8>, CoreError> {
        let url = Url::parse(address).map_err(|_| denied())?;
        let host = url.host_str().ok_or_else(denied)?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || !self
                .grants
                .iter()
                .any(|p| matches!(p, Permission::Net { host: allowed } if allowed == host))
        {
            return Err(denied());
        }
        let Some(net) = &self.ports.net else {
            return Err(CoreError::new(ErrorCode::Offline, "the network is unavailable"));
        };
        {
            // A second tile, resize or restart must not buy another request.
            let mut times = self.ports.next_get.lock().await;
            let now = self.ports.app.mono_ms();
            let next = times.entry(self.id.0.clone()).or_default();
            if *next > now {
                return Err(CoreError::new(
                    ErrorCode::RateLimited {
                        retry_after_ms: Some(*next - now),
                    },
                    "a widget may make one request a second",
                ));
            }
            *next = now.saturating_add(1000);
        }
        // Net checks every native hop and uses redirect:error and credentials:omit on the web.
        let mut request = Request::get(url, Service::Widget(self.id.clone()));
        request.retry = Retry::NONE;
        request.max_bytes = Some(MAX_RESPONSE);
        request.public_only = true;
        for (name, value) in headers.iter() {
            if !matches!(
                name,
                "cookie" | "cookie2" | "host" | "connection" | "transfer-encoding" | "content-length"
            ) && !name.starts_with("proxy-")
                && !name.starts_with("sec-")
            {
                request.headers.append(name, value);
            }
        }
        let response = net
            .send(request)
            .await
            .map_err(|e| CoreError::new(e.code, "widget request failed"))?;
        Ok(response.body)
    }

    fn path(&self) -> Result<String, CoreError> {
        if !self.grants.contains(&Permission::Storage) {
            return Err(denied());
        }
        Ok(format!(
            "{}/values.json",
            storage_dir(&self.ports.storage.dirs, &self.id.0)
        ))
    }

    pub async fn read(&self, key: &str) -> Result<Option<Value>, CoreError> {
        let path = self.path()?;
        Ok(self.ports.storage.load(&path).await?.remove(key))
    }

    pub async fn store(&self, key: &str, value: Value) -> Result<(), CoreError> {
        let path = self.path()?;
        let storage = &self.ports.storage;
        let _guard = storage.write.lock().await;
        let mut entries = storage.load(&path).await?;
        entries.insert(key.to_string(), value);
        let bytes = serde_json::to_vec(&entries)
            .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "cannot save this value"))?;
        if bytes.len() > MAX_STORAGE {
            return Err(full());
        }
        storage
            .files
            .write(&path, bytes)
            .await
            .map_err(|e| CoreError::new(e.code, "cannot write widget storage"))
    }
}
