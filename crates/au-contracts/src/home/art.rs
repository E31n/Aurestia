//! Pictures and sounds that somebody chose.

use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum ArtRef {
    /// A picture, a wiki file page, a Zerochan post, or any page with a preview picture.
    Link {
        url: String,
        fallback: String,
    },
    File {
        path: String,
    },
    /// The cover of the playing song.
    Cover,
    Builtin {
        id: String,
    },
}

/// A sound of at most 10 s.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum SoundRef {
    /// By its name in the skin that is in use.
    Skin {
        name: String,
    },
    Link {
        url: String,
    },
    File {
        path: String,
    },
}

/// `path` is a file, or in the browser a key for `Query::Blob`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum ArtState {
    Ready {
        path: String,
        width: u32,
        height: u32,
        /// GIF, animated WebP or APNG.
        moving: bool,
        /// Where it comes from, to give credit.
        page: Option<String>,
    },
    Loading {
        fallback: String,
    },
    Fallback {
        id: String,
        reason: ArtProblem,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ArtProblem {
    Offline,
    NotAnImage,
    TooLarge,
    Blocked,
    NotFound,
}

/// What a pasted link leads to.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtPreview {
    pub link: String,
    pub image_url: String,
    pub page: Option<String>,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub has_alpha: bool,
}

// Even a page path can identify the owner or contain a private sharing token.
macro_rules! private_debug {
    ($name:ident) => {
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($name), "(***)"))
            }
        }
    };
}

private_debug!(ArtRef);
private_debug!(SoundRef);
private_debug!(ArtState);
private_debug!(ArtPreview);
