//! Names for things. Local ids never leave the device; other devices know a song by its [`MatchKey`](crate::model::MatchKey).

use serde::{Deserialize, Serialize};

/// Milliseconds since 1970, always UTC.
pub type UnixMs = i64;

macro_rules! ids {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub i64);
    )+};
}

include!("id_names.rs");

/// `now-playing` is built in, `user.*` was made in the app, all others are reverse domain names like `dev.example.clock`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WidgetId(pub String);
