//! Keep the renderer's direct controls inside the same grant boundary as explicit actions.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::home::{Action, ArtState};
use au_contracts::json::Problem;
use au_contracts::widget::{Bind, Block, Live, Node, NumberValue, Permission, TextValue};
use serde_json::Value;

use super::data::Targets;
use crate::catalog::{self, AppData, Resolved};
use crate::manifest::problem;

#[derive(Default)]
pub(super) struct Controls {
    ids: BTreeSet<String>,
    pub references: BTreeSet<String>,
    pub pictures: BTreeMap<String, ArtState>,
}

impl Controls {
    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    pub fn check(&mut self, root: &mut Node, grants: &[Permission], preview: bool) {
        self.ids.clear();
        self.references.clear();
        self.visit(root, grants, preview);
        self.pictures.retain(|key, _| self.references.contains(key));
    }

    fn visit(&mut self, node: &mut Node, grants: &[Permission], preview: bool) {
        let see = |name: &str| {
            grants
                .iter()
                .any(|p| matches!(p, Permission::See { topic } if topic == name))
        };
        let act = |name: &str| {
            !preview
                && grants
                    .iter()
                    .any(|p| matches!(p, Permission::Do { area } if area == name))
        };
        if !see("playing") {
            node.common.pulse = 0.0;
        }
        let permitted = match &mut node.block {
            Block::Column { children, .. }
            | Block::Row { children, .. }
            | Block::Scroll { children }
            | Block::Grid { children, .. }
            | Block::Carousel { children, .. }
            | Block::Stack { children }
            | Block::Ring { children, .. } => {
                for child in children {
                    self.visit(child, grants, preview);
                }
                true
            }
            Block::Picture { art, .. } => {
                // Only the engine can supply a Ready path. Guest-created ArtState objects are untrusted.
                let trusted = match art {
                    ArtState::Loading { fallback } if !fallback.is_empty() => {
                        self.references.insert(fallback.clone());
                        self.pictures.get(fallback.as_str())
                    }
                    _ => None,
                };
                *art = trusted.cloned().unwrap_or_else(|| ArtState::Loading {
                    fallback: String::new(),
                });
                true
            }
            Block::Slider { of, .. } | Block::Toggle { of, .. } => match of {
                Bind::Volume | Bind::Position | Bind::Speed | Bind::Pitch | Bind::Muted => act("playback"),
                Bind::Crossfade | Bind::Eq | Bind::Ambient { .. } => act("sound"),
                Bind::Shuffle | Bind::Repeat | Bind::Autoplay => act("queue"),
                Bind::Liked => act("library"),
                _ => false,
            },
            Block::Stars { .. } => act("library"),
            Block::Lyric { .. } => see("lyrics"),
            Block::Spectrum { .. } => see("playing"),
            _ => true,
        };
        if !permitted {
            node.block = Block::Space;
        }
        let live = |v: Live| match v {
            Live::Clock => true,
            Live::Volume | Live::Sleep => see("sound"),
            Live::Position | Live::Left | Live::Progress | Live::Beat | Live::Level => see("playing"),
            _ => false,
        };
        match &mut node.block {
            Block::Text { value, .. } if matches!(&*value, TextValue::Live(v) if !live(*v)) => {
                *value = TextValue::Fixed(String::new());
            }
            Block::Ring { value, .. } | Block::Bar { value, .. } if matches!(&*value, NumberValue::Live(v) if !live(*v)) =>
            {
                *value = NumberValue::Fixed(0.0);
            }
            _ => {}
        }
        for id in [&node.common.press, &node.common.hold].into_iter().flatten() {
            self.ids.insert(id.clone());
        }
    }
}

/// A script may return a picture reference just like a block. Never turn arbitrary text into
/// a file lookup or network request. The engine supplies the states of approved references.
pub(super) fn picture_refs(tree: &mut Value, depth: usize, remaining: &mut usize) {
    if depth > 12 || *remaining == 0 {
        return;
    }
    *remaining -= 1;
    if tree.get("kind").and_then(Value::as_str) == Some("picture")
        && let Some(art) = tree.get_mut("art")
        && art.is_string()
    {
        *art = serde_json::json!({"kind":"loading","fallback":art.take()});
    }
    if let Some(children) = tree.get_mut("children").and_then(Value::as_array_mut) {
        for child in children {
            if *remaining == 0 {
                break;
            }
            picture_refs(child, depth + 1, remaining);
        }
    }
}

pub(super) fn resolve(
    actions: Vec<Action>,
    grants: &[Permission],
    lists: &Targets,
    app: &dyn AppData,
    problems: &mut Vec<Problem>,
) -> Vec<Resolved> {
    let mut effects = Vec::new();
    let mut opened = false;
    if actions.len() > 4 {
        problems.push(problem("press", "a press can run at most four actions"));
    }
    for mut action in actions.into_iter().take(4) {
        if !grants.contains(&catalog::needs(&action)) {
            problems.push(problem("press", "the widget does not have permission for this action"));
            continue;
        }
        if action.name == "web.open" {
            if opened {
                problems.push(problem("press", "a press can open at most one link"));
                continue;
            }
            opened = true;
        }
        action.grants = Some(grants.to_vec());
        if lists.resolve(&mut action).is_none() {
            problems.push(problem("press", "the widget has no such list"));
            continue;
        }
        match catalog::resolve(&action, app) {
            Ok(effect) => effects.push(effect),
            Err(error) => problems.push(problem("press", error.to_string())),
        }
    }
    effects
}
