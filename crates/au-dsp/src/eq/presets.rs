//! Presets and an optional, caller-supplied catalogue of headphone measurements.

use std::collections::BTreeMap;

use au_contracts::audio::{EqCurve, EqShape};
pub use au_contracts::engine::HeadphoneHit as Headphone;
use au_contracts::error::{CoreError, ErrorCode};

use super::parse_autoeq_report;

/// Stable keys for the sound panel to localise. Each curve starts with headroom for its boost.
pub fn builtin_presets() -> Vec<(&'static str, EqCurve)> {
    let mut bass = EqCurve::flat();
    bass.preamp_db = -4.0;
    bass.bands[2].shape = EqShape::LowShelf;
    bass.bands[2].gain_db = 4.0;
    bass.bands[2].q = 0.7;

    let mut vocal = EqCurve::flat();
    vocal.preamp_db = -3.0;
    vocal.bands[3].gain_db = -1.5;
    vocal.bands[6].gain_db = 3.0;
    vocal.bands[6].q = 0.85;

    let mut treble = EqCurve::flat();
    treble.preamp_db = -3.0;
    treble.bands[7].shape = EqShape::HighShelf;
    treble.bands[7].gain_db = 3.0;
    treble.bands[7].q = 0.7;

    let mut loudness = bass.clone();
    loudness.bands[7] = treble.bands[7];
    loudness.bands[7].gain_db = 2.0;

    vec![
        ("flat", EqCurve::flat()),
        ("bass", bass),
        ("vocal", vocal),
        ("treble", treble),
        ("loudness", loudness),
    ]
}

#[derive(Debug)]
struct Entry {
    hit: Headphone,
    searchable: String,
    curve: EqCurve,
}

/// Empty by default. The DSP crate contains no third-party measurements and does no file I/O.
#[derive(Debug, Default)]
pub struct HeadphoneIndex {
    entries: BTreeMap<String, Entry>,
}

impl HeadphoneIndex {
    /// Open UTF-8 bytes beginning with an `AUEQ1` line. Each subsequent line has tab-separated
    /// key, model, measurement author, then one field per AutoEq directive. Keys must be unique.
    pub fn open(bytes: &[u8]) -> Result<Self, CoreError> {
        let corrupt = |line| CoreError::new(ErrorCode::Corrupt, format!("invalid headphone index on line {line}"));
        let text = std::str::from_utf8(bytes).map_err(|_| corrupt(1))?;
        let mut lines = text.lines();
        if lines.next() != Some("AUEQ1") {
            return Err(corrupt(1));
        }
        let mut entries = BTreeMap::new();
        for (i, row) in lines.enumerate() {
            let invalid = || corrupt(i + 2);
            let mut fields = row.splitn(4, '\t').map(str::trim);
            let key = fields.next().ok_or_else(invalid)?;
            let name = fields.next().ok_or_else(invalid)?;
            let measured_by = fields.next().ok_or_else(invalid)?;
            let text = fields.next().ok_or_else(invalid)?.replace('\t', "\n");
            if key.is_empty() || name.is_empty() || measured_by.is_empty() || entries.contains_key(key) {
                return Err(invalid());
            }
            let report = parse_autoeq_report(&text).map_err(|_| invalid())?;
            if report.omitted > 0 {
                return Err(invalid());
            }
            let entry = Entry {
                hit: Headphone {
                    key: key.to_owned(),
                    name: name.to_owned(),
                    measured_by: measured_by.to_owned(),
                },
                searchable: format!(
                    "{} {} {} {}",
                    normalise(name),
                    normalise(measured_by),
                    name.to_lowercase(),
                    measured_by.to_lowercase()
                ),
                curve: report.curve,
            };
            entries.insert(key.to_owned(), entry);
        }
        Ok(Self { entries })
    }

    /// Match model and measurement author, ignoring case, punctuation and spacing in model numbers.
    pub fn search(&self, text: &str) -> Vec<Headphone> {
        let terms: Vec<_> = text
            .split_whitespace()
            .map(normalise)
            .filter(|s| !s.is_empty())
            .collect();
        self.entries
            .values()
            .filter(|entry| terms.iter().all(|term| matches_term(&entry.searchable, term)))
            .map(|entry| entry.hit.clone())
            .collect()
    }

    pub fn curve(&self, key: &str) -> Option<EqCurve> {
        self.entries.get(key).map(|entry| entry.curve.clone())
    }
}

fn matches_term(searchable: &str, term: &str) -> bool {
    // A single initial distinguishes measurement authors, e.g. "Lab B" from "Lab A".
    if term.chars().count() == 1 {
        searchable
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word.starts_with(term))
    } else {
        searchable.contains(term)
    }
}

fn normalise(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
