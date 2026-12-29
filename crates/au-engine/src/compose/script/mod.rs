//! Plugins that are scripts. They answer the same calls as a plugin that is a program, at an address on this computer,
//! so that everything behind it is the same: the source, its switch, its token and its pages.

mod world;

#[cfg(all(test, not(target_os = "android")))]
mod tests;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;

use au_script::{Limits, Script, Stop};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{Method, Response, StatusCode, header};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, oneshot};
use url::form_urlencoded;

use self::world::Door;
pub(super) use self::world::World;

const PRELUDE: &str = include_str!("plugin.js");
/// Of one script. A slow page must not hold up the song that was asked for meanwhile.
const MOST_WORKERS: usize = 4;
const MOST_BODY: usize = 64 * 1024;
/// Everything else that is asked for with GET is a page for the browser.
const CALLS: [&str; 11] = [
    "manifest",
    "health",
    "search",
    "tracks",
    "albums",
    "artists",
    "playlists",
    "lyrics",
    "similar",
    "stream",
    "changes",
];

/// One script and the instances it runs in.
pub(super) struct Plugin {
    world: Arc<World>,
    main: String,
    token: String,
    idle: Mutex<Vec<Worker>>,
    room: Arc<Semaphore>,
    /// Somebody was on one of its pages, maybe to sign in.
    pub(super) visited: Notify,
}

// The caller may leave while the thread is still starting or running a call.
type Place = Arc<OwnedSemaphorePermit>;
type Job = (String, oneshot::Sender<Result<String, Stop>>, Place);

/// A thread with one instance. It ends when nobody has its sender any more.
struct Worker(mpsc::Sender<Job>);

#[derive(Deserialize)]
struct Answer {
    status: u16,
    json: Option<Value>,
    html: Option<String>,
    to: Option<String>,
}

impl Plugin {
    /// Loads the script once, to know that it can be.
    pub(super) async fn load(world: World, main: String, token: String) -> Result<Arc<Self>, String> {
        let plugin = Self {
            world: Arc::new(world),
            main,
            token,
            idle: Mutex::default(),
            room: Arc::new(Semaphore::new(MOST_WORKERS)),
            visited: Notify::new(),
        };
        let worker = plugin.worker(plugin.place().await?).await.map_err(|stop| {
            tracing::warn!(plugin = %plugin.world.id, %stop, "a plugin cannot be loaded");
            stop.brief()
        })?;
        plugin.keep(worker);
        Ok(Arc::new(plugin))
    }

    /// Lets it fetch what it wants to have at hand. `Err` says what went wrong.
    pub(super) async fn refresh(&self) -> Result<(), String> {
        let answer = self.ask(json!({ "what": "refresh" })).await?;
        match answer.json {
            Some(error) if answer.status >= 400 => Err(error["message"].as_str().unwrap_or_default().to_owned()),
            _ => Ok(()),
        }
    }

    pub(super) async fn serve(self: Arc<Self>, listener: TcpListener) {
        let app = Router::new().fallback(respond).with_state(self);
        if let Err(error) = axum::serve(listener, app).await {
            tracing::warn!(%error, "a plugin cannot be reached any more");
        }
    }

    async fn place(&self) -> Result<Place, String> {
        self.room
            .clone()
            .acquire_owned()
            .await
            .map(Arc::new)
            .map_err(|error| error.to_string())
    }

    async fn worker(&self, starting: Place) -> Result<Worker, Stop> {
        let (sender, jobs) = mpsc::channel::<Job>();
        let (ready, started) = oneshot::channel();
        let (world, main) = (self.world.clone(), self.main.clone());
        let work = move || {
            let mut script = match Script::start(Limits::PLUGIN, PRELUDE, &main, Door(world)) {
                Ok(script) => script,
                Err(stop) => return drop(ready.send(Err(stop))),
            };
            drop(starting);
            let _ = ready.send(Ok(()));
            while let Ok((call, answer, _place)) = jobs.recv() {
                let _ = answer.send(script.call(&call));
                if !script.is_alive() {
                    break;
                }
            }
        };
        thread::Builder::new()
            .name("plugin".into())
            // The engine needs some of it for itself, on top of the limit for scripts.
            .stack_size(4 << 20)
            .spawn(work)
            .map_err(|error| Stop::Failed(error.to_string()))?;
        started
            .await
            .map_err(|_| Stop::Failed("the plugin did not start".into()))??;
        Ok(Worker(sender))
    }

    fn keep(&self, worker: Worker) {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner).push(worker);
    }

    async fn ask(&self, call: Value) -> Result<Answer, String> {
        let failed = |stop: Stop| {
            tracing::warn!(plugin = %self.world.id, %stop, "a plugin was stopped");
            stop.to_string()
        };
        let place = self.place().await?;
        let idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner).pop();
        let worker = match idle {
            Some(worker) => worker,
            None => self.worker(place.clone()).await.map_err(failed)?,
        };
        let (tell, answer) = oneshot::channel();
        let gone = || "the plugin has gone".to_owned();
        worker
            .0
            .send((call.to_string(), tell, place.clone()))
            .map_err(|_| gone())?;
        // Cancellation drops the sender. The job keeps its place until the thread finishes the call.
        let text = match answer.await.map_err(|_| gone())? {
            Ok(text) => text,
            Err(stop @ Stop::Killed(_)) => return Err(failed(stop)),
            Err(stop) => {
                self.keep(worker);
                return Err(failed(stop));
            }
        };
        self.keep(worker);
        serde_json::from_str(&text).map_err(|error| error.to_string())
    }

    async fn answer(&self, request: Request) -> Result<Response<Body>, StatusCode> {
        let (head, body) = request.into_parts();
        let header = |name| {
            head.headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("")
        };
        // A page in the browser could reach us under a name of its own.
        let host = header(header::HOST);
        if !matches!(
            host.rsplit_once(':').map_or(host, |(name, _)| name),
            "127.0.0.1" | "localhost"
        ) {
            return Err(StatusCode::FORBIDDEN);
        }
        let path: Vec<String> = head
            .uri
            .path()
            .split('/')
            .filter(|part| !part.is_empty())
            .map(decode)
            .collect();
        let query: BTreeMap<String, String> = head
            .uri
            .query()
            .map(|query| form_urlencoded::parse(query.as_bytes()).into_owned().collect())
            .unwrap_or_default();
        let is_call = path.first().is_some_and(|name| CALLS.contains(&name.as_str()));
        if !is_call {
            if head.method != Method::GET {
                return Err(StatusCode::METHOD_NOT_ALLOWED);
            }
            let call = json!({ "what": "page", "path": head.uri.path(), "query": query });
            let answer = self.ask(call).await;
            // Going somewhere else is what follows a form or a sign-in.
            if answer.as_ref().is_ok_and(|answer| answer.to.is_some()) {
                self.visited.notify_one();
            }
            return Ok(page(answer));
        }
        let expected = format!("Bearer {}", self.token);
        if path[0] != "manifest" && !same(header(header::AUTHORIZATION).as_bytes(), expected.as_bytes()) {
            let error = json!({ "code": "unauthorized", "message": "the token is wrong", "retryAfterMs": null });
            return Ok(send(401, "application/json", error.to_string()));
        }
        let body = to_bytes(body, MOST_BODY)
            .await
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let call = json!({ "what": "call", "path": path, "query": query, "body": body });
        Ok(match self.ask(call).await {
            Ok(answer) => send(
                answer.status,
                "application/json",
                answer.json.unwrap_or(Value::Null).to_string(),
            ),
            Err(message) => {
                let error = json!({ "code": "unavailable", "message": message, "retryAfterMs": null });
                send(500, "application/json", error.to_string())
            }
        })
    }
}

async fn respond(State(plugin): State<Arc<Plugin>>, request: Request) -> Response<Body> {
    match plugin.answer(request).await {
        Ok(response) => response,
        Err(status) => send(status.as_u16(), "text/plain", String::new()),
    }
}

fn page(answer: Result<Answer, String>) -> Response<Body> {
    let Ok(answer) = answer else {
        return send(500, "text/plain", "The plugin failed.".into());
    };
    // Only another site in the open, or a page of its own.
    let to = answer
        .to
        .filter(|to| to.starts_with("https://") || (to.starts_with('/') && !to.starts_with("//")));
    let status = if to.is_some() { 302 } else { answer.status };
    let mut response = send(status, "text/html", answer.html.unwrap_or_default());
    let rules = [
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action 'self'",
        ),
    ];
    for (name, value) in rules {
        response
            .headers_mut()
            .insert(name, header::HeaderValue::from_static(value));
    }
    if let Some(to) = to.and_then(|to| header::HeaderValue::from_str(&to).ok()) {
        response.headers_mut().insert(header::LOCATION, to);
    }
    response
}

fn send(status: u16, kind: &str, body: String) -> Response<Body> {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if let Ok(kind) = header::HeaderValue::from_str(&format!("{kind}; charset=utf-8")) {
        response.headers_mut().insert(header::CONTENT_TYPE, kind);
    }
    response
}

/// `%20` and the like. Not `+`, which is one in a path.
fn decode(part: &str) -> String {
    let part = part.replace('+', "%2B").replace('=', "%3D").replace('&', "%26");
    form_urlencoded::parse(part.as_bytes())
        .next()
        .map(|(text, _)| text.into_owned())
        .unwrap_or_default()
}

/// Takes as long for a wrong token as for the right one.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}
