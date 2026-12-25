//! A fake transport that answers like Jellyfin, and the pieces every test builds.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::platform::Secret;
use au_contracts::provider::{SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::{BodyStream, CertificateRules, Headers, Method, Net, NetConfig, Transport, TransportRequest};
use au_provider_jellyfin::JellyfinProvider;
use au_testkit::FakeRuntime;
use serde_json::{Value, json};
use url::Url;

pub const SOURCE: SourceId = SourceId(7);
pub const BASE: &str = "http://jellyfin.example.invalid";
pub const TOKEN: &str = "token-abc-123";
pub const PASSWORD: &str = "invented-listener-password";

#[derive(Clone)]
pub struct Seen {
    pub method: Method,
    pub url: Url,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn path(&self) -> &str {
        self.url.path()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)
    }

    pub fn query(&self, name: &str) -> Option<String> {
        self.url
            .query_pairs()
            .find(|(key, _)| key.as_ref() == name)
            .map(|(_, value)| value.into_owned())
    }

    pub fn json_body(&self) -> Value {
        serde_json::from_slice(&self.body).expect("the request body is JSON")
    }
}

pub fn query_of(url: &Url) -> BTreeMap<String, String> {
    url.query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect()
}

pub enum Answer {
    Json(Value),
    Status(u16, Vec<u8>),
    Error(CoreError),
}

impl Answer {
    pub fn json(value: Value) -> Self {
        Self::Json(value)
    }

    pub fn status(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self::Status(status, body.into())
    }
}

type Handler = dyn Fn(&Seen) -> Answer + Send + Sync;

pub struct FakeJellyfin {
    seen: Mutex<Vec<Seen>>,
    handler: Box<Handler>,
}

impl FakeJellyfin {
    pub fn new(handler: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            seen: Mutex::new(Vec::new()),
            handler: Box::new(handler),
        })
    }

    pub fn seen(&self) -> Vec<Seen> {
        lock(&self.seen).clone()
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Transport for FakeJellyfin {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        let seen = Seen {
            method: request.method,
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: request.body.as_bytes().to_vec(),
        };
        lock(&self.seen).push(seen.clone());
        let answer = (self.handler)(&seen);
        let url = request.url;
        Box::pin(async move {
            match answer {
                Answer::Error(error) => Err(error),
                Answer::Json(value) => {
                    let body = serde_json::to_vec(&value).unwrap_or_default();
                    Ok(stream(200, url, "application/json", body))
                }
                Answer::Status(status, body) => Ok(stream(status, url, "application/octet-stream", body)),
            }
        })
    }
}

fn stream(status: u16, url: Url, content_type: &str, body: Vec<u8>) -> BodyStream {
    let mut headers = Headers::new();
    headers.insert("content-type", content_type);
    headers.insert("content-length", body.len().to_string());
    let chunks = futures_util::stream::iter(vec![Ok::<Vec<u8>, CoreError>(body)]);
    BodyStream::from_stream(status, url, headers, chunks)
}

pub fn net_with(fake: Arc<FakeJellyfin>, rt: Arc<dyn Runtime>) -> Arc<Net> {
    let transport: Arc<dyn Transport> = fake;
    let config = NetConfig {
        certificates: Arc::new(CertificateRules::new()),
        transport: Some(transport),
    };
    Net::new(config, rt)
}

pub fn fake_net(
    handler: impl Fn(&Seen) -> Answer + Send + Sync + 'static,
) -> (Arc<FakeRuntime>, Arc<FakeJellyfin>, Arc<Net>) {
    let rt = FakeRuntime::new();
    let fake = FakeJellyfin::new(handler);
    let net = net_with(fake.clone(), rt.clone());
    (rt, fake, net)
}

pub fn config() -> SourceConfig {
    SourceConfig {
        id: SOURCE,
        kind: SourceKind::Jellyfin,
        name: "Home".into(),
        enabled: true,
        priority: 0,
        base_url: Some(BASE.into()),
        username: Some("listener".into()),
        options: json!({
            "userId": "user-1",
            "deviceName": "Living room",
            "deviceId": "aurestia-device-1",
        }),
    }
}

pub fn token_provider(net: Arc<Net>, rt: Arc<FakeRuntime>) -> JellyfinProvider {
    JellyfinProvider::with_token(config(), Secret::new(TOKEN), net, rt).expect("provider builds")
}

pub fn public_info(name: &str, version: &str) -> Value {
    json!({
        "ServerName": name,
        "Version": version,
        "ProductName": "Jellyfin Server",
    })
}

pub fn login_result(token: &str, user_id: &str) -> Value {
    json!({
        "AccessToken": token,
        "User": { "Id": user_id, "Name": "Listener" },
        "ServerId": "server-1",
    })
}

pub fn user(id: &str) -> Value {
    json!({ "Id": id, "Name": "Listener" })
}

pub fn page(items: Vec<Value>) -> Value {
    let total = items.len();
    json!({
        "Items": items,
        "TotalRecordCount": total,
        "StartIndex": 0,
    })
}

pub fn music_views() -> Value {
    page(vec![
        json!({ "Id": "view-music", "Name": "Music", "CollectionType": "music" }),
        json!({ "Id": "view-movies", "Name": "Movies", "CollectionType": "movies" }),
    ])
}

pub fn token_header(token: &str) -> String {
    format!(
        "MediaBrowser Client=\"Aurestia\", Device=\"Living room\", DeviceId=\"aurestia-device-1\", Version=\"{}\", Token=\"{token}\"",
        env!("CARGO_PKG_VERSION")
    )
}

pub fn password_header() -> String {
    format!(
        "MediaBrowser Client=\"Aurestia\", Device=\"Living room\", DeviceId=\"aurestia-device-1\", Version=\"{}\"",
        env!("CARGO_PKG_VERSION")
    )
}
