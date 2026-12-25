//! HTTP adapters for the two translation services.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Secret, Service};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::{Method, Net, Request, Response, Retry};
use au_store::db::Db;
use au_store::media::MediaRepo;
use serde_json::{Value, json};
use url::Url;

use super::{Translator, invalid_reply, primary};
use crate::lrclib::HttpClient;

const DAY_MS: i64 = 86_400_000;
const LIMIT: usize = 500;
const SEPARATOR: &str = " ⟪◆⟫ ";

impl HttpClient for Net {
    fn send(&self, request: Request) -> BoxFut<'_, Result<Response, CoreError>> {
        Box::pin(Net::send(self, request))
    }
}

fn request(method: Method, url: Url) -> Request {
    let mut req = Request::new(method, url, Service::Translate);
    req.retry = Retry::NONE;
    req.max_bytes = Some(1024 * 1024);
    #[cfg(not(target_family = "wasm"))]
    req.headers.insert("user-agent", crate::lrclib::client_name());
    req
}

pub struct MyMemory {
    http: Arc<dyn HttpClient>,
    media: MediaRepo,
    rt: Arc<dyn Runtime>,
}

impl MyMemory {
    pub fn new(http: Arc<dyn HttpClient>, db: Db, rt: Arc<dyn Runtime>) -> Self {
        Self {
            http,
            media: MediaRepo::new(db),
            rt,
        }
    }

    async fn query(&self, text: &str, pair: &str) -> Result<String, CoreError> {
        let mut url = Url::parse("https://api.mymemory.translated.net/get")
            .map_err(|_| CoreError::new(ErrorCode::Internal, "invalid translation endpoint"))?;
        url.query_pairs_mut()
            .append_pair("q", text)
            .append_pair("langpair", pair);
        let response = match self.http.send(request(Method::Get, url)).await {
            Ok(response) => response,
            Err(error) if matches!(error.code, ErrorCode::RateLimited { .. }) => return Err(self.exhausted().await),
            Err(error) => return Err(error),
        };
        let body: Value = response.json()?;
        let status = &body["responseStatus"];
        let translated = body["responseData"]["translatedText"]
            .as_str()
            .unwrap_or_default()
            .trim();
        if body["quotaFinished"] == true
            || status == 429
            || status == "429"
            || [translated, body["responseDetails"].as_str().unwrap_or_default()]
                .iter()
                .any(|msg| {
                    let lower = msg.to_ascii_lowercase();
                    lower.contains("mymemory warning") || lower.contains("daily limit") || lower.contains("daily quota")
                })
        {
            return Err(self.exhausted().await);
        }
        if (!status.is_null() && status != 200 && status != "200") || translated.is_empty() {
            return Err(invalid_reply());
        }
        Ok(translated.to_owned())
    }

    async fn exhausted(&self) -> CoreError {
        let now = self.rt.unix_ms();
        let wait = DAY_MS - now.rem_euclid(DAY_MS);
        if let Err(error) = self.media.defer_translation(now.saturating_add(wait)).await {
            tracing::warn!(code = ?error.code, "could not remember the daily translation limit");
        }
        daily_limit(wait)
    }

    async fn batch(&self, lines: &[String], pair: &str) -> Result<Vec<String>, CoreError> {
        if lines.len() == 1 {
            let mut rest = lines[0].as_str();
            let mut parts = Vec::new();
            while !rest.is_empty() {
                let (piece, tail) = rest.split_at(rest.floor_char_boundary(LIMIT));
                parts.push(self.query(piece, pair).await?);
                rest = tail;
            }
            return Ok(vec![parts.join(" ")]);
        }
        let answer = self.query(&lines.join(SEPARATOR), pair).await?;
        let split: Vec<_> = answer.split(SEPARATOR.trim()).map(str::trim).collect();
        if split.len() == lines.len() && split.iter().all(|line| !line.is_empty()) {
            return Ok(split.into_iter().map(str::to_owned).collect());
        }
        // Some language pairs drop punctuation. Never shift a result onto the next line.
        let mut out = Vec::with_capacity(lines.len());
        for line in lines {
            out.push(self.query(line, pair).await?);
        }
        Ok(out)
    }
}

fn daily_limit(wait: i64) -> CoreError {
    CoreError::new(
        ErrorCode::RateLimited {
            retry_after_ms: Some(wait as u64),
        },
        "MyMemory has reached its daily translation limit. Try again tomorrow.",
    )
}

fn batch_len(lines: &[String]) -> usize {
    let mut bytes = 0;
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            bytes += SEPARATOR.len();
        }
        bytes += line.len();
        if bytes > LIMIT || line.contains(SEPARATOR.trim()) {
            return i.max(1);
        }
    }
    lines.len()
}

impl Translator for MyMemory {
    fn batch_len(&self, lines: &[String]) -> usize {
        batch_len(lines)
    }

    fn translate<'a>(
        &'a self,
        lines: &'a [String],
        from: Option<&'a str>,
        to: &'a str,
    ) -> BoxFut<'a, Result<Vec<String>, CoreError>> {
        Box::pin(async move {
            let now = self.rt.unix_ms();
            if let Some(until) = self.media.translation_resume_at().await?
                && until > now
            {
                return Err(daily_limit(until.saturating_sub(now)));
            }
            let pair = format!("{}|{to}", from.unwrap_or("autodetect"));
            let mut out = Vec::with_capacity(lines.len());
            let mut rest = lines;
            // One batch at a time so a quota answer also stops all later batches and fallbacks.
            while !rest.is_empty() {
                let (batch, tail) = rest.split_at(batch_len(rest));
                out.extend(self.batch(batch, &pair).await?);
                rest = tail;
            }
            Ok(out)
        })
    }
}

pub struct LibreTranslate {
    http: Arc<dyn HttpClient>,
    url: Url,
    key: Option<Secret>,
}

impl LibreTranslate {
    pub fn new(http: Arc<dyn HttpClient>, address: &str, key: Option<Secret>) -> Result<Self, CoreError> {
        let invalid = || CoreError::new(ErrorCode::InvalidInput, "invalid LibreTranslate address");
        let mut url = Url::parse(address.trim()).map_err(|_| invalid())?;
        if !matches!(url.scheme(), "https" | "http")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(invalid());
        }
        url.set_query(None);
        url.set_fragment(None);
        let path = url.path().trim_end_matches('/');
        let path = if path.ends_with("/translate") {
            path.to_owned()
        } else {
            format!("{path}/translate")
        };
        url.set_path(&path);
        Ok(Self { http, url, key })
    }
}

impl Translator for LibreTranslate {
    fn batch_len(&self, lines: &[String]) -> usize {
        lines.len().min(32)
    }

    fn translate<'a>(
        &'a self,
        lines: &'a [String],
        from: Option<&'a str>,
        to: &'a str,
    ) -> BoxFut<'a, Result<Vec<String>, CoreError>> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(lines.len());
            for chunk in lines.chunks(32) {
                let mut body =
                    json!({"q":chunk, "source":from.unwrap_or("auto"), "target":primary(to), "format":"text"});
                if let Some(key) = &self.key {
                    body["api_key"] = Value::String(key.expose().to_owned());
                }
                let mut req = request(Method::Post, self.url.clone());
                req.headers.insert("content-type", "application/json");
                req.body = body.to_string().into();
                let reply: Value = self.http.send(req).await?.json()?;
                match &reply["translatedText"] {
                    Value::Array(values) if values.len() == chunk.len() => {
                        for value in values {
                            out.push(value.as_str().ok_or_else(invalid_reply)?.to_owned());
                        }
                    }
                    Value::String(text) if chunk.len() == 1 => out.push(text.clone()),
                    _ => return Err(invalid_reply()),
                }
            }
            Ok(out)
        })
    }
}
