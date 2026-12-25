//! Similarity features for 22,050 Hz mono audio.

/// Bliss 0.14, feature version 2. Keep this layout readable on the web too.
pub const FEATURE_COUNT: usize = 23;

/// A missing vector (short audio or a browser build) is never stored as a song of zeros.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Features(pub Option<[f32; FEATURE_COUNT]>);

impl Features {
    pub fn to_le_bytes(self) -> Option<Vec<u8>> {
        self.0
            .map(|values| values.into_iter().flat_map(f32::to_le_bytes).collect())
    }

    pub fn from_le_bytes(bytes: &[u8]) -> Option<Self> {
        let (words, tail) = bytes.as_chunks::<4>();
        let words: &[[u8; 4]; FEATURE_COUNT] = words.try_into().ok()?;
        let values = words.map(f32::from_le_bytes);
        (tail.is_empty() && values.iter().all(|x| x.is_finite())).then_some(Self(Some(values)))
    }
}

/// Analyse one excerpt. The decoder supplies mono samples at 22,050 Hz.
#[cfg(not(target_family = "wasm"))]
pub fn features(pcm: &[f32]) -> Features {
    const _: () = assert!(bliss_audio::NUMBER_FEATURES == FEATURE_COUNT);
    let values = bliss_audio::Song::analyze(pcm)
        .ok()
        .and_then(|analysis| <[f32; FEATURE_COUNT]>::try_from(analysis.as_vec()).ok())
        .filter(|values| values.iter().all(|x| x.is_finite()));
    Features(values)
}

#[cfg(target_family = "wasm")]
pub fn features(_: &[f32]) -> Features {
    Features(None)
}

/// Map squared separation to [0, 1). Keep the thirteen correlated chroma
/// descriptors from drowning out timbre. Unknown songs are never neighbours.
pub fn distance(a: &Features, b: &Features) -> f32 {
    let (Some(a), Some(b)) = (&a.0, &b.0) else {
        return 1.0;
    };
    let mut squared = 0.0;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        let weight = match i {
            0 => 0.25,
            1..=9 => 1.0,
            _ => 3.0 / 13.0,
        };
        squared += weight * (x - y).powi(2);
    }
    (squared / (1.0 + squared)).sqrt()
}
