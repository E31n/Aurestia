//! Built-in lobbies. The backup scene and character are drawn by the app itself, so there is no picture to ship.

use au_contracts::home::HomeDoc;
use au_contracts::json::Problem;
use sha2::{Digest as _, Sha256};

const FILES: [&str; 15] = [
    include_str!("../../../../assets/presets/signal.json"),
    include_str!("../../../../assets/presets/snowline.json"),
    include_str!("../../../../assets/presets/velvet.json"),
    include_str!("../../../../assets/presets/harvest.json"),
    include_str!("../../../../assets/presets/shelf.json"),
    include_str!("../../../../assets/presets/night.json"),
    include_str!("../../../../assets/presets/samizdat.json"),
    include_str!("../../../../assets/presets/radiograph.json"),
    include_str!("../../../../assets/presets/afterimage.json"),
    include_str!("../../../../assets/presets/witching.json"),
    include_str!("../../../../assets/presets/orrery.json"),
    include_str!("../../../../assets/presets/remnant.json"),
    include_str!("../../../../assets/presets/flaming-dome.json"),
    include_str!("../../../../assets/presets/sanguine.json"),
    include_str!("../../../../assets/presets/goldtassel.json"),
];

/// The lobbies that come with the app. The first one is what a new user sees.
pub fn builtin_presets() -> Result<Vec<HomeDoc>, Vec<Problem>> {
    let mut docs = Vec::with_capacity(FILES.len());
    let mut problems = Vec::new();
    for text in FILES {
        match serde_json::from_str::<HomeDoc>(text) {
            Ok(doc) => docs.push(doc),
            Err(error) => problems.push(Problem {
                path: format!("presets[{}]", docs.len() + problems.len()),
                message: error.to_string(),
            }),
        }
    }
    if problems.is_empty() { Ok(docs) } else { Err(problems) }
}

/// Another value as soon as one of the built-in lobbies changes, so the store takes the new ones once.
pub fn edition() -> String {
    let mut hash = Sha256::new();
    for text in FILES {
        hash.update(text.as_bytes());
    }
    hash.finalize()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
