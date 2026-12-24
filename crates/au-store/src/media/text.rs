//! How the lines of lyrics are written down for the search.
//!
//! `au-lyrics` reads all formats. The store only keeps what it found, so there is one place that knows them.

/// One line with its time, if the lyrics have times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordLine {
    pub start_ms: Option<u32>,
    pub text: String,
}

pub(super) fn write_lines(lines: &[WordLine]) -> String {
    let mut out = String::new();
    for line in lines {
        // A line break inside a line would make two of it.
        let text = line.text.replace(['\n', '\r'], " ");
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if let Some(ms) = line.start_ms {
            out.push_str(&ms.to_string());
        }
        out.push('\t');
        out.push_str(text);
        out.push('\n');
    }
    out
}

pub(crate) fn read_lines(stored: &str) -> impl Iterator<Item = (Option<u32>, &str)> {
    stored.lines().filter_map(|line| {
        let (ms, text) = line.split_once('\t')?;
        Some((ms.parse().ok(), text))
    })
}
