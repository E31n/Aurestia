//! The Japanese dictionary inside the app.

use std::sync::OnceLock;

use au_contracts::library::Readings;
use au_contracts::lyrics::LyricsDoc;
use au_lyrics::ja::{DictSource, Japanese};

/// Unpacked when the first text needs it, so nobody waits for it at the start.
#[derive(Default)]
pub(super) struct Embedded(OnceLock<Option<Japanese>>);

impl Embedded {
    fn japanese(&self) -> Option<&Japanese> {
        self.0
            .get_or_init(|| {
                Japanese::load(DictSource::Embedded)
                    .inspect_err(|error| tracing::warn!(code = ?error.code, "no Japanese readings"))
                    .ok()
            })
            .as_ref()
    }
}

/// Everything else reads the same with and without a dictionary.
fn is_foreign(text: &str) -> bool {
    text.chars().any(|c| ('\u{3040}'..='\u{9fff}').contains(&c))
}

impl Readings for Embedded {
    fn for_search(&self, text: &str) -> String {
        if !is_foreign(text) {
            return String::new();
        }
        self.japanese()
            .map(|japanese| japanese.for_search(text))
            .unwrap_or_default()
    }

    fn annotate(&self, doc: &mut LyricsDoc) {
        if doc.lines.iter().any(|line| is_foreign(&line.text))
            && let Some(japanese) = self.japanese()
        {
            japanese.annotate(doc);
        }
    }
}
