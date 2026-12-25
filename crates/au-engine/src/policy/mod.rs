//! Which version of a song plays, and in which quality.
//!
//! `versions` of a track arrive sorted, best first, so the first one that can be played now is the best. A copy on
//! this device always plays as it is. A server stream is capped by the quality setting of the network it goes over,
//! but only when that makes it smaller: a lossy file is never asked for above its own bit rate.

use std::sync::Arc;

use au_contracts::engine::{Quality, SettingsSlice};
use au_contracts::ids::{SourceId, VersionId};
use au_contracts::model::{AudioFormat, Availability, Codec, Track, TrackVersion};
use au_contracts::platform::Network;
use au_contracts::provider::StreamRequest;
use au_contracts::rt::TaskHandle;
use tokio::sync::watch;

use crate::handlers::playback;
use crate::spine::EngineCx;

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let mut network = cx.platform.network();
    let mut settings = cx.slices.settings.watch();
    let seen = online_limit(*network.borrow_and_update(), &settings.borrow_and_update());
    Some(cx.spawn(follow(cx.clone(), network, settings, seen)))
}

/// Calls [`playback::look_again`] only when the next song's choice could differ: the network went offline or back, or
/// the quality setting that applies to this network changed.
async fn follow(
    cx: EngineCx,
    mut network: watch::Receiver<Network>,
    mut settings: watch::Receiver<Arc<SettingsSlice>>,
    mut seen: Option<Quality>,
) {
    loop {
        tokio::select! {
            biased;
            () = cx.stopping() => return,
            () = news(&mut network) => {}
            () = news(&mut settings) => {}
        }
        let next = {
            let settings_now = settings.borrow();
            online_limit(*network.borrow(), &settings_now)
        };
        if next != seen {
            seen = next;
            playback::look_again(&cx);
        }
    }
}

/// Waits for a new value. A sender that is gone never sends one again.
async fn news<T>(from: &mut watch::Receiver<T>) {
    if from.changed().await.is_err() {
        std::future::pending().await
    }
}

/// The quality limit for a server stream, or `None` when there is no network for one.
fn online_limit(network: Network, settings: &Arc<SettingsSlice>) -> Option<Quality> {
    let settings: &SettingsSlice = settings;
    match network {
        Network::Unmetered => Some(settings.quality_wifi()),
        Network::Metered => Some(settings.quality_metered()),
        Network::Offline => None,
        _ => Some(settings.quality_wifi()),
    }
}

/// What counts besides the song itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayEnv {
    pub network: Network,
    /// The version the user picked for this song.
    pub prefer: Option<VersionId>,
    pub wifi: Quality,
    pub metered: Quality,
    /// These do not answer at the moment.
    pub offline_sources: Vec<SourceId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub version: VersionId,
    pub request: StreamRequest,
    /// The server makes something smaller of it first.
    pub transcoded: bool,
}

/// `None`: no version can be played. A pinned version wins when it can be played now, else the best playable one does.
pub fn choose(track: &Track, env: &PlayEnv) -> Option<Choice> {
    let pinned = env
        .prefer
        .and_then(|id| track.versions.iter().find(|version| version.id == id))
        .filter(|version| playable(version, env));
    let version = pinned.or_else(|| track.versions.iter().find(|version| playable(version, env)))?;
    Some(choice_of(version, env))
}

/// A copy on this device plays always. A server version only when there is a route to its source.
fn playable(version: &TrackVersion, env: &PlayEnv) -> bool {
    match version.availability {
        Availability::Local | Availability::Downloaded => true,
        Availability::Online => env.network != Network::Offline && !env.offline_sources.contains(&version.source),
        Availability::Missing => false,
        _ => false,
    }
}

fn choice_of(version: &TrackVersion, env: &PlayEnv) -> Choice {
    if !matches!(version.availability, Availability::Online) {
        return Choice {
            version: version.id,
            request: original(),
            transcoded: false,
        };
    }
    let limit = quality_limit(quality_for(env));
    let transcoded = limit.is_some_and(|limit| needs_smaller(&version.format, limit));
    let request = match limit {
        Some(limit) if transcoded => StreamRequest {
            max_kbps: Some(limit),
            accept: vec![Codec::Opus, Codec::Mp3],
            start_ms: 0,
        },
        _ => original(),
    };
    Choice {
        version: version.id,
        request,
        transcoded,
    }
}

fn original() -> StreamRequest {
    StreamRequest {
        max_kbps: None,
        accept: Vec::new(),
        start_ms: 0,
    }
}

fn quality_for(env: &PlayEnv) -> Quality {
    match env.network {
        Network::Metered => env.metered,
        Network::Offline => Quality::Original,
        _ => env.wifi,
    }
}

fn quality_limit(quality: Quality) -> Option<u32> {
    match quality {
        Quality::Original => None,
        Quality::Kbps320 => Some(320),
        Quality::Kbps256 => Some(256),
        Quality::Kbps192 => Some(192),
        Quality::Kbps128 => Some(128),
        Quality::Kbps96 => Some(96),
        _ => None,
    }
}

/// Whether asking the server for the limit really makes the file smaller. A lossy file of unknown bit rate is left
/// alone: there is no way to tell whether the limit would ask for more than it holds.
fn needs_smaller(format: &AudioFormat, limit: u32) -> bool {
    format.is_lossless() || format.bitrate_kbps.is_some_and(|bitrate| bitrate > limit)
}
