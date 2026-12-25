//! The ListenBrainz API: checking a token, submitting listens and saying what plays now.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Secret, Service};
use au_net::http::{Body, Method, Net, Request, Retry};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::play::Play;
use crate::queue::LISTENBRAINZ_BATCH;

const SUBMIT: &str = "https://api.listenbrainz.org/1/submit-listens";
const VALIDATE: &str = "https://api.listenbrainz.org/1/validate-token";
const CLIENT: &str = "Aurestia";
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;

/// ListenBrainz takes listens with a user token in the `Authorization` header.
#[derive(Clone)]
pub struct ListenBrainz {
    net: Arc<Net>,
}

impl ListenBrainz {
    pub fn new(net: Arc<Net>) -> Self {
        Self { net }
    }

    /// Checks a user token and gives the name of the ListenBrainz user it belongs to.
    pub async fn validate_token(&self, token: &Secret) -> Result<String, CoreError> {
        let url = endpoint(VALIDATE)?;
        let mut request = Request::new(Method::Get, url, Service::ListenBrainz);
        request
            .headers
            .insert("authorization", format!("Token {}", token.expose()));
        request.headers.insert("accept", "application/json");
        request.max_bytes = Some(MAX_RESPONSE_BYTES);
        request.retry = Retry::NONE;
        let response = self.net.send(request).await?;
        let answer: Validated = response.json()?;
        if !answer.valid {
            return Err(CoreError::new(
                ErrorCode::Unauthorized,
                "ListenBrainz did not accept the token",
            ));
        }
        match answer.user_name {
            Some(name) if !name.is_empty() => Ok(name),
            _ => Err(CoreError::new(
                ErrorCode::Corrupt,
                "ListenBrainz answered with no user name",
            )),
        }
    }

    /// Sends finished listens that waited in the outbox, with the time each one began.
    pub async fn submit(&self, token: &Secret, plays: &[Play]) -> Result<(), CoreError> {
        if plays.is_empty() {
            return Ok(());
        }
        if plays.len() > usize::try_from(LISTENBRAINZ_BATCH).unwrap_or(usize::MAX) {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                "too many listens in one ListenBrainz request",
            ));
        }
        let payload = Submission {
            listen_type: "import",
            payload: plays.iter().map(|play| listen(play, true)).collect(),
        };
        self.post(token, &payload).await
    }

    /// Announces what just began. ListenBrainz keeps this only for a while; it is not a finished listen.
    pub async fn playing_now(&self, token: &Secret, play: &Play) -> Result<(), CoreError> {
        let payload = Submission {
            listen_type: "playing_now",
            payload: vec![listen(play, false)],
        };
        self.post(token, &payload).await
    }

    async fn post(&self, token: &Secret, submission: &Submission<'_>) -> Result<(), CoreError> {
        let body = serde_json::to_vec(submission).map_err(|error| {
            CoreError::new(
                ErrorCode::Internal,
                format!("a listen cannot be written: {error}"),
            )
        })?;
        let url = endpoint(SUBMIT)?;
        let mut request = Request::new(Method::Post, url, Service::ListenBrainz);
        request
            .headers
            .insert("authorization", format!("Token {}", token.expose()));
        request.headers.insert("content-type", "application/json");
        request.headers.insert("accept", "application/json");
        request.body = Body::bytes(body);
        request.max_bytes = Some(MAX_RESPONSE_BYTES);
        request.retry = Retry::NONE;
        self.net.send(request).await?;
        Ok(())
    }
}

fn endpoint(text: &str) -> Result<Url, CoreError> {
    Url::parse(text).map_err(|_| CoreError::new(ErrorCode::Internal, "the ListenBrainz address is invalid"))
}

fn listen(play: &Play, with_time: bool) -> Listen<'_> {
    Listen {
        listened_at: with_time.then_some(play.started_at / 1000),
        track_metadata: TrackMetadata {
            artist_name: &play.artist,
            track_name: &play.title,
            release_name: play.album.as_deref().filter(|name| !name.is_empty()),
            additional_info: AdditionalInfo {
                duration_ms: play.duration_ms,
                submission_client: CLIENT,
            },
        },
    }
}

#[derive(Deserialize)]
struct Validated {
    #[serde(default)]
    valid: bool,
    #[serde(default)]
    user_name: Option<String>,
}

#[derive(Serialize)]
struct Submission<'a> {
    listen_type: &'static str,
    payload: Vec<Listen<'a>>,
}

#[derive(Serialize)]
struct Listen<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    listened_at: Option<i64>,
    track_metadata: TrackMetadata<'a>,
}

#[derive(Serialize)]
struct TrackMetadata<'a> {
    artist_name: &'a str,
    track_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_name: Option<&'a str>,
    additional_info: AdditionalInfo,
}

#[derive(Serialize)]
struct AdditionalInfo {
    duration_ms: u32,
    submission_client: &'static str,
}
