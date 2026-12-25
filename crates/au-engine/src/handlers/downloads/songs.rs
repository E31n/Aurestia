//! Turning a target into the versions to download.

use std::collections::BTreeSet;

use au_contracts::engine::{PlayTarget, SourceState};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::model::{Availability, Track};
use au_contracts::platform::Network;

use crate::policy::{self, PlayEnv};
use crate::spine::EngineCx;

pub(super) struct Chosen {
    pub(super) track: TrackId,
    pub(super) version: VersionId,
}

pub(super) struct Selection {
    pub(super) chosen: Vec<Chosen>,
    pub(super) covered: BTreeSet<TrackId>,
}

pub(super) async fn choose_for(
    cx: &EngineCx,
    what: &PlayTarget,
    left_out: &BTreeSet<TrackId>,
) -> Result<Selection, CoreError> {
    let library = cx.library();
    let entries = library.expand(what).await?;
    let env = env(cx);
    let mut covered = BTreeSet::new();
    let mut chosen: Vec<Chosen> = Vec::new();
    for entry in entries {
        covered.insert(entry.track);
        if left_out.contains(&entry.track) {
            continue;
        }
        let track = match library.track(entry.track).await {
            Ok(track) => track,
            Err(error) if error.code == ErrorCode::NotFound => continue,
            Err(error) => return Err(error),
        };
        let Some(version) = version_of(&track, &env) else {
            continue;
        };
        if !chosen.iter().any(|item| item.version == version) {
            chosen.push(Chosen {
                track: entry.track,
                version,
            });
        }
    }
    Ok(Selection { chosen, covered })
}

pub(super) async fn covered(cx: &EngineCx, what: &PlayTarget) -> Result<BTreeSet<TrackId>, CoreError> {
    Ok(cx
        .library()
        .expand(what)
        .await?
        .into_iter()
        .map(|entry| entry.track)
        .collect())
}

fn version_of(track: &Track, env: &PlayEnv) -> Option<VersionId> {
    let choice = policy::choose(track, env)?;
    let version = track.versions.iter().find(|version| version.id == choice.version)?;
    if version.availability == Availability::Online {
        Some(version.id)
    } else {
        None
    }
}

fn env(cx: &EngineCx) -> PlayEnv {
    let settings = cx.slices.settings.get();
    let sources = cx.slices.sources.get();
    PlayEnv {
        // A download may be chosen while the device is offline; the offline worker waits for the network itself.
        network: Network::Unmetered,
        prefer: None,
        wifi: settings.quality_wifi(),
        metered: settings.quality_metered(),
        offline_sources: sources
            .sources
            .iter()
            .filter(|source| matches!(source.state, SourceState::Offline))
            .map(|source| source.config.id)
            .collect(),
    }
}
