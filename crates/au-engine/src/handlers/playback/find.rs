//! From a song to something that can be played: the policy picks a version, and its source says where the sound is.

use std::sync::Arc;

use au_contracts::audio::{MixPlan, PlayItem, PlayToken};
use au_contracts::engine::{SourceState, SourceStatus};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, UnixMs, VersionId};
use au_contracts::model::{AudioFormat, Track, TrackVersion};
use au_contracts::provider::{Providers, StreamRequest, StreamSource};

use crate::policy::{self, PlayEnv};
use crate::spine::EngineCx;

pub struct Search {
    pub track: TrackId,
    /// These versions did not work.
    pub tried: Vec<VersionId>,
    pub allow_saver: bool,
    /// The one the user has picked.
    pub prefer: Option<VersionId>,
    /// The song before it, when it shall go on from there without a pause.
    pub after: Option<Box<Track>>,
}

pub struct Found {
    pub track: Track,
    pub version: TrackVersion,
    pub source: StreamSource,
    pub transcoded: bool,
    pub substitute: bool,
    /// How it goes on from the song before it.
    pub mix: Option<MixPlan>,
    found_at: UnixMs,
}

pub enum Lost {
    /// The library could not tell anything about the song.
    Song(CoreError),
    /// No version is left. With the error of the last one, when there was one to try.
    Versions(Option<CoreError>),
}

impl Found {
    pub fn item(&self, token: PlayToken, mix: Option<MixPlan>) -> PlayItem {
        PlayItem {
            token,
            track: self.track.id,
            source: self.source.clone(),
            format: self.format(),
            gain: if self.substitute {
                Default::default()
            } else {
                self.version.gain
            },
            trim: self.track.trim,
            duration_ms: self.track.duration_ms,
            album: self.version.album.as_ref().map(|album| album.id),
            mix,
        }
    }

    pub fn format(&self) -> AudioFormat {
        match &self.source {
            StreamSource::Http { format, .. } => *format,
            _ => self.version.format,
        }
    }

    /// The address was good and is so no longer. One that was too old from the first moment means that a clock goes
    /// wrong somewhere: asking for the next one would not help, and never end.
    pub fn has_expired(&self, now: UnixMs) -> bool {
        match &self.source {
            StreamSource::Http {
                expires_at: Some(at), ..
            } => self.found_at < *at && *at <= now,
            _ => false,
        }
    }
}

/// These failures apply to a whole source or the phone's connection. A bad
/// recording (including 404) still uses the bounded per-track skip policy.
pub(super) fn source_failure(error: &CoreError) -> bool {
    matches!(
        error.code,
        ErrorCode::Offline
            | ErrorCode::Timeout
            | ErrorCode::Unauthorized
            | ErrorCode::PermissionDenied
            | ErrorCode::Certificate { .. }
            | ErrorCode::RateLimited { .. }
            | ErrorCode::StorageFull
            | ErrorCode::BlockedByBrowser
    )
}

pub(super) fn preferred_error(
    previous: Option<CoreError>,
    next: Option<CoreError>,
    android: bool,
) -> Option<CoreError> {
    if android && previous.as_ref().is_some_and(source_failure) && !next.as_ref().is_some_and(source_failure) {
        previous
    } else {
        next.or(previous)
    }
}

/// Takes one version after the other until one has an address. `known` hears of the song as soon as the library has
/// told about it: a slow source must not keep the title from the screen.
pub async fn find(cx: &EngineCx, search: Search, known: impl Fn(&Track)) -> Result<Found, Lost> {
    let track = cx.library().track(search.track).await.map_err(Lost::Song)?;
    known(&track);
    let env = env(cx, search.prefer);
    let mut left = track.clone();
    left.versions.retain(|version| !search.tried.contains(&version.id));
    let mut last_error = None;
    let mut try_saver = search.allow_saver && search.tried.is_empty();
    while let Some(choice) = policy::choose(&left, &env) {
        let Some(place) = left.versions.iter().position(|version| version.id == choice.version) else {
            break;
        };
        let version = left.versions.remove(place);
        // Match once per play, even when fallback has several source versions.
        if std::mem::take(&mut try_saver)
            && let Some(source) = super::saver::resolve(cx, &track).await
        {
            return Ok(Found {
                track,
                version,
                source,
                transcoded: true,
                substitute: true,
                // A different master must not use the original beat grid.
                mix: None,
                found_at: cx.rt.unix_ms(),
            });
        }
        // A copy on this device is what it is, whatever the policy wanted the server to make of it.
        let copy = cx.local(version.id).await;
        let transcoded = choice.transcoded && copy.is_none();
        let source = match copy {
            Some(copy) => Ok(copy),
            None => resolve(cx, &version, &choice.request).await,
        };
        match source {
            Ok(source) => {
                let mix = match &search.after {
                    Some(before) => cx.plan(before, &track).await,
                    None => None,
                };
                return Ok(Found {
                    track,
                    version,
                    source,
                    transcoded,
                    substitute: false,
                    mix,
                    found_at: cx.rt.unix_ms(),
                });
            }
            Err(error) => {
                tracing::debug!(version = version.id.0, code = ?error.code, "no address: {}", error.message);
                last_error = preferred_error(last_error, Some(error), cfg!(target_os = "android"));
            }
        }
    }
    // Filtered server versions still explain why a missing local copy
    // cannot be replaced. Preserve stronger source errors from other versions.
    if cfg!(target_os = "android")
        && !last_error.as_ref().is_some_and(source_failure)
        && left.versions.iter().any(|v| {
            v.availability == au_contracts::model::Availability::Online
                && (env.network == au_contracts::platform::Network::Offline || env.offline_sources.contains(&v.source))
        })
    {
        last_error = Some(CoreError::new(ErrorCode::Offline, "source offline"));
    }
    Err(Lost::Versions(last_error))
}

async fn resolve(cx: &EngineCx, version: &TrackVersion, request: &StreamRequest) -> Result<StreamSource, CoreError> {
    let unavailable = || CoreError::new(ErrorCode::NotFound, "source no longer active").from_source(version.source);
    let provider = cx.providers.get(version.source).ok_or_else(unavailable)?;
    let result = provider.resolve(&version.item, request).await;
    // A source can be removed or replaced while its old provider is still answering.
    if cx
        .providers
        .get(version.source)
        .is_some_and(|active| Arc::ptr_eq(&active, &provider))
    {
        result
    } else {
        Err(unavailable())
    }
}

fn env(cx: &EngineCx, prefer: Option<VersionId>) -> PlayEnv {
    let settings = cx.slices.settings.get();
    let sources = cx.slices.sources.get();
    let silent = |source: &&SourceStatus| matches!(source.state, SourceState::Offline);
    PlayEnv {
        network: cx.slices.system.get().network,
        prefer,
        wifi: settings.quality_wifi(),
        metered: settings.quality_metered(),
        offline_sources: sources
            .sources
            .iter()
            .filter(silent)
            .map(|source| source.config.id)
            .collect(),
    }
}
