//! Smart playlists as SQL.

mod fold;

use std::hash::{DefaultHasher, Hash, Hasher};

use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;

pub use fold::{fold_text, nfkc};

pub(crate) fn register(conn: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    conn.create_scalar_function("au_fold", 1, flags, |ctx| {
        let text = ctx.get::<String>(0)?;
        Ok(fold(&text))
    })?;
    conn.create_scalar_function("au_shuffle", 3, flags, |ctx| {
        let mut hash = DefaultHasher::new();
        (ctx.get::<i64>(0)?, ctx.get::<i64>(1)?, ctx.get::<i64>(2)?).hash(&mut hash);
        Ok(hash.finish() as i64)
    })
}

fn fold(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        fold_text(text)
    }
}
