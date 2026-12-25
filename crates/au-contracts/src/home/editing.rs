//! Changing, saving and sharing a lobby.

use serde::{Deserialize, Serialize};

use super::{Action, ArtState, Hero, HomeDoc, Motion, Rect, Scene, SkinRef, Tile};
use crate::ids::PresetId;
use crate::widget::{Permission, WidgetReview};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum LayoutKind {
    Landscape,
    Portrait,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum EditOp {
    MoveTiles { layout: LayoutKind, tiles: Vec<TileMove> },
    AddTile { layout: LayoutKind, tile: Tile },
    RemoveTiles { layout: LayoutKind, tiles: Vec<String> },
    SetTile { layout: LayoutKind, tile: Tile },
    Reorder { layout: LayoutKind, tile: String, to: u32 },
    SetScene { scene: Scene },
    SetHero { hero: Option<Hero> },
    SetSkin { skin: SkinRef },
    SetMotion { motion: Motion },
    ResetLayout { layout: LayoutKind },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TileMove {
    pub id: String,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum EditError {
    #[error("this tile is gone")]
    NoSuchTile,
    #[error("there is already a tile with this id")]
    DuplicateId,
    #[error("a layout holds at most 60 tiles")]
    TooManyTiles,
    #[error("{0}")]
    Invalid(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetSummary {
    pub id: PresetId,
    pub name: String,
    pub builtin: bool,
    pub active: bool,
    pub skin: String,
}

/// Any saved lobby with its pictures, to show it small beside the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LobbyPreview {
    pub doc: HomeDoc,
    pub scene: ArtState,
    pub hero: ArtState,
}

/// What a theme pack contains and wants, shown before anything of it is used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackReview {
    /// SHA-256 of what was read. `HomeIntent::ConfirmImport` names it.
    pub id: String,
    pub name: String,
    pub author: String,
    pub license: String,
    /// Of pictures, clips and sounds.
    pub art_hosts: Vec<String>,
    pub widgets: Vec<WidgetReview>,
    /// What its tiles and pictures do when somebody touches them.
    pub actions: Vec<Action>,
    /// What these actions need.
    pub wants: Vec<Permission>,
    pub has_skin: bool,
    pub warnings: Vec<String>,
}
