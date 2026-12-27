//! What matching, store, lyrics and engine share about the library.

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::ids::{SourceId, TrackId, UnixMs, VersionId};
use crate::lyrics::LyricsDoc;
use crate::provider::RemoteTrack;
use crate::rt::{BoxFut, MaybeSend, MaybeSync};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyedName {
    pub name: String,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyedAlbum {
    pub title: String,
    pub key: String,
    pub artist: Option<KeyedName>,
    pub compilation: bool,
}

/// A song with the keys that recognise it. The store only compares them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyedTrack {
    pub remote: RemoteTrack,
    /// Never contains `#`, with which the store marks songs that were split by hand.
    pub key: String,
    pub sort_title: String,
    pub artists: Vec<KeyedName>,
    pub album: Option<KeyedAlbum>,
    /// Romanised title and artist, so that typing `yoru` finds 夜.
    pub reading: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertStats {
    pub new_tracks: u32,
    pub new_versions: u32,
    pub updated: u32,
    pub unchanged: u32,
}

/// What travels between the app and servers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum StateField {
    Liked { on: bool },
    Rating { stars: Option<u8> },
}

/// One change that a server still has to hear about. Source, item and kind of field are its key in the outbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outgoing {
    pub version: VersionId,
    pub source: SourceId,
    pub item: String,
    pub field: StateField,
}

/// Keeps likes and ratings the same everywhere: `plan/contracts/05-store.md`.
pub trait LikeHook: MaybeSend + MaybeSync {
    /// Asked before a change is saved, so that the change and what it sends are one transaction. An error stops the change.
    /// The store answers `Conflict` when one of these versions belongs to another song by then: ask again.
    fn outgoing(&self, track: TrackId, field: StateField) -> BoxFut<'_, Result<Vec<Outgoing>, CoreError>>;
    /// After every finished scan, before its cursor is saved. `false`: do not save it, ask for the same time again.
    fn scanned(&self, source: SourceId, items: Vec<String>, began_at: UnixMs) -> BoxFut<'_, Result<bool, CoreError>>;
    /// Runs a change of the user: no scan compares songs meanwhile, and once it is saved the servers hear of it.
    fn change<'a>(&'a self, save: BoxFut<'a, Result<(), CoreError>>) -> BoxFut<'a, Result<(), CoreError>> {
        save
    }
}

pub trait Readings: MaybeSend + MaybeSync {
    /// 夜に駆ける → yoru ni kakeru
    fn for_search(&self, text: &str) -> String;

    /// Fills in the readings of a song text that came without them. Leaves other languages alone.
    fn annotate(&self, _doc: &mut LyricsDoc) {}
}

/// Downloading never selects a dictionary. Only an explicit Use changes the
/// active choice to another dictionary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DictionaryAction {
    Install,
    Use,
    Remove,
    TurnOff,
    Cancel,
}
