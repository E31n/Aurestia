//! Walk playlist references in postorder. A shared dependency is selected only once.

use std::collections::BTreeSet;

use au_contracts::engine::{RuleField, RuleValue, SmartRules};
use au_contracts::ids::PlaylistId;
use rusqlite::{Connection, OptionalExtension};

#[derive(Default)]
pub(super) struct Graph {
    pub(super) dependencies: Vec<(PlaylistId, SmartRules)>,
    pub(super) cyclic: bool,
}

fn references(rules: &SmartRules) -> impl Iterator<Item = PlaylistId> + '_ {
    rules.rules.iter().filter_map(|rule| match (rule.field, &rule.value) {
        (RuleField::InPlaylist, RuleValue::Id(id)) => Some(PlaylistId(*id)),
        _ => None,
    })
}

pub(super) fn stored(conn: &Connection, id: PlaylistId) -> rusqlite::Result<Option<SmartRules>> {
    let raw: Option<String> = conn
        .prepare_cached("SELECT rules_json FROM playlists WHERE id = ? AND kind = 'smart'")?
        .query_row([id.0], |row| row.get(0))
        .optional()?
        .flatten();
    Ok(raw.and_then(|json| serde_json::from_str(&json).ok()))
}

pub(super) fn graph(conn: &Connection, root: Option<PlaylistId>, rules: &SmartRules) -> rusqlite::Result<Graph> {
    enum Visit {
        Enter(PlaylistId),
        Leave(PlaylistId, SmartRules),
    }
    let mut graph = Graph::default();
    let mut path = BTreeSet::from_iter(root);
    let mut done = BTreeSet::new();
    let mut stack: Vec<_> = references(rules).map(Visit::Enter).collect();
    while let Some(step) = stack.pop() {
        match step {
            Visit::Enter(id) if path.contains(&id) => graph.cyclic = true,
            Visit::Enter(id) if !done.contains(&id) => {
                if let Some(child) = stored(conn, id)? {
                    path.insert(id);
                    let next = references(&child).map(Visit::Enter).collect::<Vec<_>>();
                    stack.push(Visit::Leave(id, child));
                    stack.extend(next);
                } else {
                    done.insert(id);
                }
            }
            Visit::Enter(_) => {}
            Visit::Leave(id, child) => {
                path.remove(&id);
                done.insert(id);
                graph.dependencies.push((id, child));
            }
        }
    }
    Ok(graph)
}
