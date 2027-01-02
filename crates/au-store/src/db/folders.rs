//! The folders of the app stand in many rows. When they have moved, the rows follow.

use au_contracts::error::CoreError;
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, Transaction, params};

use super::Db;

const KEY: &str = "ui.engine.folders";
const PATHS: [(&str, &str); 4] = [
    ("downloads", "path"),
    ("cache_entries", "path"),
    ("art_cache", "path"),
    ("widgets", "path"),
];
const DOCUMENTS: [(&str, &str); 3] = [
    ("home_presets", "doc_json"),
    ("settings", "value_json"),
    ("sources", "options_json"),
];

impl Db {
    /// Call it before anything reads a path. `folders` are always the same ones in the same order.
    pub fn follow_folders(&self, folders: Vec<String>) -> BoxFut<'static, Result<(), CoreError>> {
        self.write("db.follow_folders", move |tx| {
            let saved: Option<String> = tx
                .query_row("SELECT value_json FROM settings WHERE key = ?1", [KEY], |row| {
                    row.get(0)
                })
                .optional()?;
            let before: Vec<String> = saved
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default();
            if before == folders {
                return Ok(());
            }
            for (old, new) in before.iter().zip(&folders) {
                if old != new && !old.is_empty() {
                    replace(tx, old, new)?;
                    // Some parts of the app write every path with slashes.
                    let slashes = [old, new].map(|path| path.replace('\\', "/"));
                    if slashes[0] != *old {
                        replace(tx, &slashes[0], &slashes[1])?;
                    }
                }
            }
            let text = serde_json::json!(folders).to_string();
            tx.execute(
                "INSERT INTO settings(key, value_json) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                params![KEY, text],
            )?;
            Ok(())
        })
    }
}

fn replace(tx: &Transaction<'_>, old: &str, new: &str) -> rusqlite::Result<()> {
    // Only whole names count: `data2` is not `data`.
    for end in ["/", "\\"] {
        let (old, new) = (format!("{old}{end}"), format!("{new}{end}"));
        for (table, column) in PATHS {
            tx.execute(
                &format!(
                    "UPDATE {table} SET {column} = ?2 || substr({column}, length(?1) + 1) \
                     WHERE substr({column}, 1, length(?1)) = ?1"
                ),
                params![old, new],
            )?;
        }
        let [old, new] = [old, new].map(|text| {
            let quoted = serde_json::Value::String(text).to_string();
            quoted[..quoted.len() - 1].to_owned()
        });
        for (table, column) in DOCUMENTS {
            // With the quote in front, so that only the beginning of a text is replaced.
            tx.execute(
                &format!("UPDATE {table} SET {column} = replace({column}, ?1, ?2) WHERE instr({column}, ?1) > 0"),
                params![old, new],
            )?;
        }
    }
    Ok(())
}
