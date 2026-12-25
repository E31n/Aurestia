//! Only fixed SQL fragments and locally allocated CTE names enter the statement.
//! All values, including timestamps and shuffle seeds, travel separately.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::engine::{Rule, RuleField as F, RuleOp as Op, RuleValue as V, SmartRules, TrackSort, TrackSortKey};
use au_contracts::ids::{PlaylistId, UnixMs};
use au_contracts::model::MusicalKey;
use rusqlite::Connection;
use rusqlite::types::Value;

use super::{Filter, fold, graph};
use crate::library::track_order;

const DAY: i64 = 86_400_000;
const COLUMNS: &str = "t.id, t.duration_ms, t.cover_id";
const VERSIONS: &str = "SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled \
    WHERE v.track_id = t.id AND ";

pub(super) struct Statement {
    pub sql: String,
    pub params: Vec<Value>,
}

struct Builder {
    now: UnixMs,
    params: Vec<Value>,
    smart: BTreeSet<PlaylistId>,
    ready: BTreeMap<PlaylistId, usize>,
}

pub(super) fn select(conn: &Connection, filter: &Filter, now: UnixMs, sort: TrackSort) -> rusqlite::Result<Statement> {
    let graph = graph::graph(conn, filter.playlist, &filter.rules)?;
    let mut b = Builder {
        now,
        params: Vec::new(),
        smart: graph
            .dependencies
            .iter()
            .map(|(id, _)| *id)
            .chain(filter.playlist)
            .collect(),
        ready: BTreeMap::new(),
    };
    let mut ctes = Vec::new();
    for (id, rules) in graph.dependencies {
        let index = ctes.len();
        let child = b.selection(&rules, Some(id), rules.sort, true);
        ctes.push(format!("p{index} AS MATERIALIZED ({child})"));
        b.ready.insert(id, index);
    }
    let mut sql = b.selection(&filter.rules, filter.playlist, sort, false);
    if !ctes.is_empty() {
        sql = format!("WITH {} {sql}", ctes.join(", "));
    }
    Ok(Statement { sql, params: b.params })
}

pub(super) fn order(sort: TrackSort, now: UnixMs, id: Option<PlaylistId>, params: &mut Vec<Value>) -> String {
    if sort.by != TrackSortKey::Random {
        return track_order(sort);
    }
    params.push(now.div_euclid(DAY).into());
    params.push(id.map_or(0, |id| id.0).into());
    let dir = if sort.descending { "DESC" } else { "ASC" };
    format!("au_shuffle(t.id, ?, ?) {dir}, t.id {dir}")
}

impl Builder {
    fn selection(&mut self, rules: &SmartRules, id: Option<PlaylistId>, sort: TrackSort, nested: bool) -> String {
        let mut rows: Vec<_> = rules.rules.iter().collect();
        // SQLite short-circuits AND and OR. Leave text folding until after the cheap comparisons.
        rows.sort_by_key(|r| match r.field {
            F::Title | F::Artist | F::Album | F::AlbumArtist | F::Genre | F::Codec => 2,
            F::Source | F::Lossless | F::Bpm | F::Key | F::InPlaylist => 1,
            _ => 0,
        });
        let terms: Vec<_> = rows.into_iter().map(|rule| self.predicate(rule)).collect();
        let predicate = if terms.is_empty() {
            "0".to_owned()
        } else {
            terms.join(if rules.match_all { " AND " } else { " OR " })
        };
        let mut from = format!("FROM tracks t WHERE +t.hidden = 0 AND ({predicate})");
        if let Some(limit) = rules.limit {
            let by = order(rules.sort, self.now, id, &mut self.params);
            self.params.push(limit.into());
            from.push_str(&format!(" ORDER BY {by} LIMIT ?"));
            if nested || sort == rules.sort {
                return format!("SELECT {COLUMNS} {from}");
            }
            from = format!("FROM tracks t WHERE +t.hidden = 0 AND t.id IN (SELECT t.id {from})");
        } else if nested {
            return format!("SELECT {COLUMNS} {from}");
        }
        let by = order(sort, self.now, id, &mut self.params);
        format!("SELECT {COLUMNS} {from} ORDER BY {by}")
    }

    fn predicate(&mut self, rule: &Rule) -> String {
        let test = match (rule.field, &rule.value) {
            (F::Title, V::Text(s)) => self.text("t.title", rule.op, s),
            (F::Artist, V::Text(s)) => format!(
                "EXISTS(SELECT 1 FROM track_artists ta JOIN artists a ON a.id = ta.artist_id \
                 WHERE ta.track_id = t.id AND {})",
                self.text("a.name", rule.op, s)
            ),
            (F::Album, V::Text(s)) => format!(
                "EXISTS(SELECT 1 FROM albums a WHERE a.id = t.album_id AND {})",
                self.text("a.title", rule.op, s)
            ),
            (F::AlbumArtist, V::Text(s)) => format!(
                "EXISTS(SELECT 1 FROM albums al JOIN artists a ON a.id = al.artist_id \
                 WHERE al.id = t.album_id AND {})",
                self.text("a.name", rule.op, s)
            ),
            (F::Genre, V::Text(s)) => format!(
                "EXISTS(SELECT 1 FROM track_genres tg JOIN genres g ON g.id = tg.genre_id \
                 WHERE tg.track_id = t.id AND {})",
                self.text("g.name", rule.op, s)
            ),
            (F::Year, _) => self.numeric("t.year", rule),
            (F::DurationMs, _) => self.numeric("t.duration_ms", rule),
            (F::Rating, _) => self.numeric("t.rating", rule),
            (F::PlayCount, _) => self.numeric("t.play_count", rule),
            (F::SkipCount, _) => self.numeric("t.skip_count", rule),
            (F::Liked, V::Flag(on)) => {
                self.params.push(i64::from(*on).into());
                "t.liked = ?".into()
            }
            (field @ (F::LastPlayed | F::Added), V::Days(days)) => {
                self.params.push(self.now.saturating_sub(i64::from(*days) * DAY).into());
                self.params.push(self.now.into());
                let column = if field == F::Added {
                    "t.added_at"
                } else {
                    "t.last_played_at"
                };
                format!("{column} BETWEEN ? AND ?")
            }
            // Keep the negation inside the subquery. An absent measurement never qualifies.
            (F::Bpm, _) => return analysis(self.numeric("bpm", rule), rule.negate),
            (F::Key, V::Text(s)) => {
                let name = fold(s);
                let key = (0..24)
                    .map(|n| MusicalKey {
                        pitch_class: n % 12,
                        minor: n >= 12,
                    })
                    .find(|key| key.camelot().eq_ignore_ascii_case(&name));
                self.params.push(key.map_or(-1, |k| i64::from(k.pitch_class)).into());
                self.params.push(i64::from(key.is_some_and(|k| k.minor)).into());
                return analysis("key_pitch = ? AND key_minor = ?".into(), rule.negate);
            }
            (F::Source, V::Id(id)) => {
                self.params.push((*id).into());
                format!("EXISTS({VERSIONS}+v.source_id = ?)")
            }
            (F::Codec, V::Text(s)) => {
                self.params.push(fold(s).into());
                format!("EXISTS({VERSIONS}v.codec = ? COLLATE NOCASE)")
            }
            (F::Lossless, V::Flag(on)) => {
                self.params.push(i64::from(*on).into());
                // No enabled version is an unknown format. SQL NULL still passes a negated rule.
                "(SELECT max(v.codec IN ('flac', 'alac', 'wav', 'aiff')) FROM track_versions v \
                 JOIN sources s ON s.id = v.source_id AND s.enabled WHERE v.track_id = t.id) = ?"
                    .into()
            }
            (F::InPlaylist, V::Id(id)) => {
                let list = PlaylistId(*id);
                if let Some(index) = self.ready.get(&list) {
                    format!("t.id IN (SELECT id FROM p{index})")
                } else if self.smart.contains(&list) {
                    // A back edge in old data. Never refer to a CTE that depends on this one.
                    "0".into()
                } else {
                    self.params.push((*id).into());
                    "t.id IN (SELECT track_id FROM playlist_items WHERE playlist_id = ?)".into()
                }
            }
            _ => return "0".into(),
        };
        if rule.negate {
            format!("({test}) IS NOT TRUE")
        } else {
            format!("({test})")
        }
    }

    fn text(&mut self, column: &str, op: Op, s: &str) -> String {
        self.params.push(fold(s).into());
        match op {
            Op::StartsWith => format!("instr(au_fold({column}), ?) = 1"),
            Op::Contains => format!("instr(au_fold({column}), ?) > 0"),
            _ => format!("au_fold({column}) = ?"),
        }
    }

    fn numeric(&mut self, column: &str, rule: &Rule) -> String {
        match &rule.value {
            V::Range { from, to } => {
                self.params.extend([Value::Real(*from), Value::Real(*to)]);
                format!("{column} BETWEEN ? AND ?")
            }
            V::Number(n) => {
                self.params.push((*n).into());
                let op = match rule.op {
                    Op::GreaterThan => ">",
                    Op::LessThan => "<",
                    _ => "=",
                };
                format!("{column} {op} ?")
            }
            _ => "0".into(),
        }
    }
}

fn analysis(test: String, negate: bool) -> String {
    let negation = if negate { "NOT" } else { "" };
    format!("t.id IN (SELECT track_id FROM analysis WHERE {negation} ({test}))")
}
