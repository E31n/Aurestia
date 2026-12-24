//! Widgets: what a tile shows, and what a widget is allowed to do.

mod frame;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::FileInput;
use crate::home::{Emblem, Size};
use crate::ids::WidgetId;
use crate::json::Problem;

pub use self::frame::*;

/// One string in JSON: `"library"`, `"do:queue"`, `"net:api.example.com"`, `"storage"`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum Permission {
    /// Read a topic of the app's data.
    See { topic: String },
    /// Run actions of an area.
    Do { area: String },
    /// HTTPS to exactly this host.
    Net { host: String },
    /// Keep its own data.
    Storage,
}

impl From<String> for Permission {
    fn from(text: String) -> Self {
        if text == "storage" {
            Self::Storage
        } else if let Some(area) = text.strip_prefix("do:") {
            Self::Do { area: area.into() }
        } else if let Some(host) = text.strip_prefix("net:") {
            Self::Net { host: host.into() }
        } else {
            Self::See { topic: text }
        }
    }
}

impl From<Permission> for String {
    fn from(permission: Permission) -> Self {
        match permission {
            Permission::See { topic } => topic,
            Permission::Do { area } => format!("do:{area}"),
            Permission::Net { host } => format!("net:{host}"),
            Permission::Storage => "storage".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum WidgetSource {
    Folder(String),
    Zip(FileInput),
    Url(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum WidgetKind {
    Blocks,
    Script,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum WidgetOrigin {
    Builtin,
    Installed,
    /// Made in the app.
    Own,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetInfo {
    pub id: WidgetId,
    pub name: String,
    pub version: String,
    pub author: String,
    pub kind: WidgetKind,
    pub origin: WidgetOrigin,
    pub grants: Vec<Permission>,
    /// In units of the lobby.
    pub min: Size,
    pub default: Size,
    pub max: Size,
    pub settings: Vec<SettingField>,
    /// A skin may have another one for it.
    pub emblem: Option<Emblem>,
    pub state: WidgetState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum WidgetState {
    Ready,
    /// It took too long too often.
    Suspended {
        reason: String,
    },
    Broken {
        reason: String,
    },
}

/// What a widget is and wants, shown before it is installed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetReview {
    /// SHA-256 of what was read. `WidgetIntent::Install` names it.
    pub id: String,
    pub info: WidgetInfo,
    pub wants: Vec<Permission>,
    /// What the installed version could not do yet.
    pub added_since_last: Vec<Permission>,
    pub art_hosts: Vec<String>,
    /// What this app could not read in it.
    pub problems: Vec<Problem>,
}

/// One setting of a widget, for every tile of its own. Written in one object: `{ "key": "rows", "kind": "number", "max": 10, … }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingField {
    pub key: String,
    pub label: String,
    #[serde(flatten)]
    pub kind: FieldKind,
    #[serde(default)]
    pub default: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum FieldKind {
    Text {
        #[serde(default = "FieldKind::text_max")]
        max: u16,
    },
    Number {
        #[serde(default)]
        min: f64,
        #[serde(default = "FieldKind::number_max")]
        max: f64,
        #[serde(default = "FieldKind::number_step")]
        step: f64,
    },
    Toggle,
    Choice {
        options: Vec<String>,
    },
    Color,
    Icon,
    Picture,
    Font,
    Playlist,
    Album,
    Artist,
    Source,
    Mix,
    Page,
    Action,
}

impl FieldKind {
    fn text_max() -> u16 {
        200
    }
    fn number_max() -> f64 {
        100.0
    }
    fn number_step() -> f64 {
        1.0
    }
}

/// Everything a widget can show and do. Fills the pickers of the builder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetCatalog {
    pub data: Vec<DataEntry>,
    pub actions: Vec<ActionEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataEntry {
    /// `playing.title`
    pub path: String,
    pub label: String,
    pub list: bool,
    pub sample: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionEntry {
    /// `queue.play`
    pub name: String,
    pub label: String,
    pub args: Vec<SettingField>,
    pub needs: Permission,
}
