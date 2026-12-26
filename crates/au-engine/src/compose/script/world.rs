//! All that a script of a plugin can ask for. Whatever is not here, it cannot do.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Secret, SecretStore, Service};
use au_contracts::rt::Runtime;
use au_net::http::{Body, Method, Net, Request, Retry};
use au_script::Host;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::runtime::Handle;
use tokio::sync::watch;
use url::Url;

const MOST_BYTES: u64 = 8 << 20;
const TIMEOUT_MS: u32 = 8_000;
const MOST_TIMEOUT_MS: u32 = 60_000;
/// All files of one plugin together.
const MOST_KEPT: u64 = 32 << 20;
/// Up to one 8 MiB response per worker, including requests whose caller timed out.
const MOST_REMEMBERED: usize = super::MOST_WORKERS;

pub(in crate::compose) struct World {
    pub id: String,
    /// What the script is told about itself.
    pub me: Value,
    pub hosts: Vec<String>,
    pub service: Service,
    pub net: Arc<Net>,
    pub rt: Arc<dyn Runtime>,
    pub tokio: Handle,
    pub secrets: Arc<dyn SecretStore>,
    pub data: PathBuf,
    /// How often each file was written since the start.
    pub written: Mutex<HashMap<String, u64>>,
    pub remembered: Mutex<HashMap<[u8; 32], Remembered>>,
}

type Reply = watch::Receiver<Option<Result<Value, Refused>>>;

pub(in crate::compose) struct Remembered {
    /// An in-flight request must stay in the map until it finishes.
    until: Option<u64>,
    answer: Reply,
}

#[derive(Clone, Debug)]
pub(in crate::compose) struct Refused {
    code: &'static str,
    message: String,
    retry_after_ms: Option<u64>,
}

impl Refused {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retry_after_ms: None,
        }
    }
}

impl From<CoreError> for Refused {
    fn from(error: CoreError) -> Self {
        let (code, retry) = match error.code {
            ErrorCode::Unauthorized => ("unauthorized", None),
            ErrorCode::NotFound => ("notFound", None),
            ErrorCode::RateLimited { retry_after_ms } => ("rateLimited", retry_after_ms),
            ErrorCode::InvalidInput => ("invalid", None),
            _ => ("unavailable", None),
        };
        Self {
            code,
            message: error.message,
            retry_after_ms: retry,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "what", rename_all = "camelCase")]
enum Question {
    Me,
    Http(Http),
    Load { key: String, known: Option<u64> },
    Save { key: String, value: Option<Value> },
    Secret { key: String },
    Hide { key: String, value: Option<String> },
    Sleep { ms: u32 },
    Sha256 { text: String },
    Random { count: usize },
    Log { level: String, text: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Http {
    url: String,
    method: String,
    headers: HashMap<String, Value>,
    body: Option<String>,
    timeout_ms: Option<u32>,
    /// Sends the request once more when there is no answer by then, and takes the first good one.
    second_after_ms: Option<u32>,
    /// Remembers a good answer for so long. The request goes on when nobody waits any more.
    keep_ms: Option<u32>,
}

/// One instance of the script, asking.
pub(in crate::compose) struct Door(pub Arc<World>);

impl Host for Door {
    fn ask(&mut self, question: &str) -> String {
        let answer = match serde_json::from_str(question) {
            Ok(question) => self.0.clone().answer(question),
            Err(error) => Err(Refused::new("invalid", format!("that cannot be asked: {error}"))),
        };
        let answer = match answer {
            Ok(value) => json!({ "value": value }),
            Err(Refused {
                code,
                message,
                retry_after_ms,
            }) => json!({ "error": { "code": code, "message": message, "retryAfterMs": retry_after_ms } }),
        };
        answer.to_string()
    }
}

impl World {
    fn answer(self: Arc<Self>, question: Question) -> Result<Value, Refused> {
        match question {
            Question::Me => Ok(self.me.clone()),
            Question::Http(http) => {
                let world = self.clone();
                self.tokio.block_on(world.http(http))
            }
            Question::Load { key, known } => self.load(&key, known),
            Question::Save { key, value } => self.save(&key, value),
            Question::Secret { key } => {
                let found = self.tokio.block_on(self.secrets.get(&self.secret(&key)?))?;
                Ok(found.map_or(Value::Null, |secret| secret.expose().into()))
            }
            Question::Hide { key, value } => {
                let name = self.secret(&key)?;
                self.tokio.block_on(async {
                    match value {
                        Some(value) => self.secrets.set(&name, &Secret::new(value)).await,
                        None => self.secrets.delete(&name).await,
                    }
                })?;
                Ok(Value::Null)
            }
            Question::Sleep { ms } => {
                // Inside, because the timer looks for its runtime when it is made.
                self.tokio
                    .block_on(async { self.rt.sleep_ms(ms.min(10_000).into()).await });
                Ok(Value::Null)
            }
            Question::Sha256 { text } => Ok(Sha256::digest(text).to_vec().into()),
            Question::Random { count } => {
                let mut bytes = vec![0; count.min(1_024)];
                getrandom::fill(&mut bytes).map_err(|_| Refused::new("unavailable", "no random numbers"))?;
                Ok(bytes.into())
            }
            Question::Log { level, text } => {
                let text: String = text.chars().take(2_000).collect();
                match level.as_str() {
                    "error" => tracing::error!(plugin = %self.id, "{text}"),
                    "warn" => tracing::warn!(plugin = %self.id, "{text}"),
                    _ => tracing::info!(plugin = %self.id, "{text}"),
                }
                Ok(Value::Null)
            }
        }
    }

    async fn http(self: Arc<Self>, ask: Http) -> Result<Value, Refused> {
        let request = self.request(&ask)?;
        let patience = u64::from(request.timeout_ms);
        let Some(keep) = ask.keep_ms.filter(|keep| *keep > 0 && request.method == Method::Get) else {
            return self.fetch(request, ask.second_after_ms).await;
        };
        let late = || Refused {
            retry_after_ms: Some(3_000),
            ..Refused::new("unavailable", "the site is very slow right now")
        };
        let mut answer = self.remembered(request, ask.second_after_ms, keep).ok_or_else(late)?;
        tokio::select! {
            () = self.rt.sleep_ms(patience) => Err(late()),
            there = answer.wait_for(Option::is_some) => match there {
                Ok(there) => there.clone().unwrap_or_else(|| Err(late())),
                Err(_) => Err(late()),
            },
        }
    }

    /// One request for all who ask the same.
    fn remembered(self: &Arc<Self>, mut request: Request, second: Option<u32>, keep: u32) -> Option<Reply> {
        // Header iteration order varies between calls. Keep no credentials or full URLs in the index.
        let mut headers: Vec<_> = request.headers.iter().collect();
        headers.sort_unstable();
        let mut hash = Sha256::new();
        hash.update(format!("{}\n{headers:?}\n", request.url));
        hash.update(request.body.as_bytes());
        let key: [u8; 32] = hash.finalize().into();
        let now = self.rt.mono_ms();
        let mut known = lock(&self.remembered);
        known.retain(|_, one| one.until.map_or_else(|| !one.answer.is_closed(), |until| until > now));
        if let Some(one) = known.get(&key) {
            return Some(one.answer.clone());
        }
        if known.len() >= MOST_REMEMBERED {
            // Evict a completed reply. If all are busy, do not start another background task.
            let (_, first) = known.iter().filter_map(|(key, one)| Some((one.until?, *key))).min()?;
            known.remove(&first);
        }
        let (tell, answer) = watch::channel(None);
        known.insert(
            key,
            Remembered {
                until: None,
                answer: answer.clone(),
            },
        );
        drop(known);
        request.timeout_ms = MOST_TIMEOUT_MS;
        let world = self.clone();
        self.tokio.spawn(async move {
            let reply = world.fetch(request, second).await;
            let success = reply
                .as_ref()
                .is_ok_and(|value| matches!(value["status"].as_u64(), Some(200..=299)));
            let mut known = lock(&world.remembered);
            if success && let Some(one) = known.get_mut(&key) {
                one.until = Some(world.rt.mono_ms().saturating_add(u64::from(keep)));
            } else {
                known.remove(&key);
            }
            drop(known);
            let _ = tell.send(Some(reply));
        });
        Some(answer)
    }

    async fn fetch(&self, request: Request, second: Option<u32>) -> Result<Value, Refused> {
        let response = match second {
            None => self.net.send(request).await,
            Some(after) => {
                let mut first = Box::pin(self.net.send(request.clone()));
                let early = tokio::select! {
                    answer = &mut first => Some(answer),
                    () = self.rt.sleep_ms(after.into()) => None,
                };
                match early {
                    Some(Ok(answer)) => Ok(answer),
                    Some(Err(_)) => self.net.send(request).await,
                    None => {
                        let mut other = Box::pin(self.net.send(request));
                        tokio::select! {
                            answer = &mut first => if answer.is_ok() { answer } else { other.await },
                            answer = &mut other => if answer.is_ok() { answer } else { first.await },
                        }
                    }
                }
            }
        }?;
        let headers: HashMap<&str, &str> = response.headers.iter().collect();
        Ok(json!({
            "status": response.status,
            "headers": headers,
            "body": String::from_utf8_lossy(&response.body),
        }))
    }

    fn request(&self, ask: &Http) -> Result<Request, Refused> {
        let url = Url::parse(&ask.url).map_err(|_| Refused::new("invalid", "that is no address"))?;
        let name = url.host_str().unwrap_or_default();
        let listed = self.hosts.iter().any(|host| match host.strip_prefix("*.") {
            Some(end) => name.strip_suffix(end).is_some_and(|rest| rest.ends_with('.')),
            None => host == name,
        });
        if url.scheme() != "https" || url.port().is_some() || !listed {
            let message = format!("{name:?} is not among the \"hosts\" of plugin.json, or not HTTPS");
            return Err(Refused::new("invalid", message));
        }
        let method = match ask.method.as_str() {
            "GET" => Method::Get,
            "HEAD" => Method::Head,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "PATCH" => Method::Patch,
            "DELETE" => Method::Delete,
            _ => return Err(Refused::new("invalid", "there is no such method")),
        };
        let mut request = Request::new(method, url, self.service.clone());
        for (name, value) in &ask.headers {
            let value = match value {
                Value::Null => continue,
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            request.headers.insert(name, value);
        }
        if let Some(body) = &ask.body {
            request.body = Body::text(body.as_str());
        }
        request.timeout_ms = ask.timeout_ms.unwrap_or(TIMEOUT_MS).clamp(500, MOST_TIMEOUT_MS);
        request.retry = Retry::NONE;
        request.max_bytes = Some(MOST_BYTES);
        request.public_only = true;
        request.any_status = true;
        Ok(request)
    }

    fn file(&self, key: &str) -> Result<PathBuf, Refused> {
        check_key(key)?;
        Ok(self.data.join(format!("{key}.json")))
    }

    fn secret(&self, key: &str) -> Result<String, Refused> {
        check_key(key)?;
        // Settings of the plugin are kept without `own`, and a script has no business with its token.
        Ok(format!("plugin:{}:own:{key}", self.id))
    }

    fn load(&self, key: &str, known: Option<u64>) -> Result<Value, Refused> {
        let file = self.file(key)?;
        let written = lock(&self.written);
        let at = written.get(key).copied().unwrap_or(0);
        if known == Some(at) && file.is_file() {
            return Ok(json!({ "at": at, "same": true }));
        }
        let Ok(text) = std::fs::read(&file) else {
            return Ok(Value::Null);
        };
        // A broken file counts as none: the plugin fetches again what it had.
        Ok(serde_json::from_slice::<Value>(&text).map_or(Value::Null, |value| json!({ "at": at, "value": value })))
    }

    fn save(&self, key: &str, value: Option<Value>) -> Result<Value, Refused> {
        let file = self.file(key)?;
        let failed = |error: std::io::Error| {
            tracing::warn!(plugin = %self.id, %error, "a plugin could not keep something");
            Refused::new("unavailable", "that could not be kept")
        };
        let mut written = lock(&self.written);
        *written.entry(key.to_owned()).or_default() += 1;
        let Some(value) = value.filter(|value| !value.is_null()) else {
            return match std::fs::remove_file(&file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(error)),
                _ => Ok(Value::Null),
            };
        };
        let text = value.to_string();
        let others: u64 = std::fs::read_dir(&self.data)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path() != file)
            .filter_map(|entry| Some(entry.metadata().ok()?.len()))
            .sum();
        if others + text.len() as u64 > MOST_KEPT {
            return Err(Refused::new("invalid", "a plugin can keep 32 MB"));
        }
        std::fs::create_dir_all(&self.data).map_err(failed)?;
        let fresh = file.with_extension("new");
        std::fs::write(&fresh, text).map_err(failed)?;
        std::fs::rename(fresh, &file).map_err(failed)?;
        Ok(Value::Null)
    }
}

fn check_key(key: &str) -> Result<(), Refused> {
    let simple = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_');
    if (1..=64).contains(&key.len()) && key.bytes().all(simple) {
        return Ok(());
    }
    Err(Refused::new("invalid", "a key has small letters, digits and dashes"))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
