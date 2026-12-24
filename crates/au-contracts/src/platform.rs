//! What the core needs from the device: folders, secrets, network, battery, files.

use std::cell::Cell;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tokio::sync::watch;

use crate::engine::SystemWarning;
use crate::error::CoreError;
use crate::ids::{SourceId, UnixMs, WidgetId};
use crate::rt::{BoxFut, MaybeSend, MaybeSync};

/// A password or token. It never shows up in logs, and cannot be written anywhere except inside [`crossing`].
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    /// The secret itself. For the request that needs it, never for a log.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if CROSSING.get() {
            to.serialize_str(&self.0)
        } else {
            Err(serde::ser::Error::custom(
                "a secret may only cross to the engine, never be written",
            ))
        }
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from).map(Self)
    }
}

/// Text that may be kept and sent, but does not show up in logs: addresses with a key in them, header values, invitations.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Private(String);

impl Private {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text itself. For using it, never for a log.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Private {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Private(***)")
    }
}

thread_local! {
    static CROSSING: Cell<bool> = const { Cell::new(false) };
}

/// While `f` runs, this thread may write secrets. Only for the two bridges between a screen and the engine (browser
/// worker, Android), never for a file, a log or the network.
pub fn crossing<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            CROSSING.set(self.0); // also after a panic
        }
    }
    let _restore = Restore(CROSSING.replace(true));
    f()
}

/// Keys: `source:<id>`, `login:<service>`, `connect:<group>`.
pub trait SecretStore: MaybeSend + MaybeSync {
    fn get<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<Option<Secret>, CoreError>>;
    fn set<'a>(&'a self, key: &'a str, value: &'a Secret) -> BoxFut<'a, Result<(), CoreError>>;
    fn delete<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<(), CoreError>>;
}

pub trait Platform: MaybeSend + MaybeSync {
    /// Folders on disk, or names in the browser's storage.
    fn dirs(&self) -> Dirs;
    fn device_name(&self) -> String;
    fn secrets(&self) -> Arc<dyn SecretStore>;
    fn network(&self) -> watch::Receiver<Network>;
    /// `None` when it only runs on mains.
    fn battery(&self) -> watch::Receiver<Option<Battery>>;
    /// For "today" and streaks.
    fn utc_offset_min(&self, at: UnixMs) -> i32;
    /// What only the platform knows: no keychain, storage that may be cleared.
    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>>;
    /// A file the user just picked, wherever it is. `Unsupported` in the browser, which hands over bytes instead.
    fn read_chosen<'a>(&'a self, path: &'a str, max_bytes: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dirs {
    pub data: String,
    pub cache: String,
    pub logs: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Network {
    #[default]
    Unmetered,
    Metered,
    /// No route at all. Whether a server answers is a matter of its provider.
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

/// The app's own files: covers, art, downloads, widgets, packs. On disk, or in the browser's private storage. Paths lie
/// inside [`Dirs`]; anything outside is `NotFound`.
pub trait Files: MaybeSend + MaybeSync {
    fn read<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<Vec<u8>, CoreError>>;
    /// A part, for playing saved songs.
    fn read_at<'a>(&'a self, path: &'a str, start: u64, len: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>>;
    /// Whole or not at all. Makes missing folders.
    fn write<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<(), CoreError>>;
    /// Returns the new length.
    fn append<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<u64, CoreError>>;
    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> BoxFut<'a, Result<(), CoreError>>;
    /// A file, or a folder with all it holds.
    fn remove<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<(), CoreError>>;
    fn list<'a>(&'a self, folder: &'a str) -> BoxFut<'a, Result<Vec<FileInfo>, CoreError>>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub name: String,
    pub folder: bool,
    pub bytes: u64,
    pub modified_at: UnixMs,
}

/// Who a request is for. Every request names one, and the settings list them all.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Service {
    Source(SourceId),
    Lrclib,
    ListenBrainz,
    LastFm,
    Art,
    Translate,
    Relay,
    /// One with a `net:` permission.
    Widget(WidgetId),
    /// Dictionary and font files of this project.
    Assets,
}
