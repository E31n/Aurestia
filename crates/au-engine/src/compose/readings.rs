//! Desktop readings. Only Japanese needs a dictionary.

#[cfg(feature = "ja")]
use std::sync::OnceLock;

use au_contracts::library::Readings;
use au_contracts::lyrics::LyricsDoc;
use au_lyrics::detect::{self, Lang};
#[cfg(feature = "ja")]
use au_lyrics::ja::{DictSource, Japanese};
use au_lyrics::{ko, zh};

#[derive(Default)]
pub(super) struct Embedded {
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    path: std::sync::Arc<OnceLock<std::path::PathBuf>>,
    #[cfg(feature = "ja")]
    dictionary: OnceLock<Option<Japanese>>,
}

impl Embedded {
    pub(super) fn new(_path: std::sync::Arc<std::sync::OnceLock<std::path::PathBuf>>) -> Self {
        Self {
            #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
            path: _path,
            #[cfg(feature = "ja")]
            dictionary: OnceLock::new(),
        }
    }

    #[cfg(feature = "ja")]
    fn japanese(&self) -> Option<&Japanese> {
        // Do not cache a miss before the user has installed the dictionary.
        #[cfg(not(feature = "ja-embedded"))]
        let path = self.path.get()?;
        self.dictionary
            .get_or_init(|| {
                #[cfg(feature = "ja-embedded")]
                let source = DictSource::Embedded;
                #[cfg(not(feature = "ja-embedded"))]
                let source = DictSource::Directory(path.clone());
                Japanese::load(source)
                    .inspect_err(|error| tracing::warn!(code = ?error.code, "no Japanese readings"))
                    .ok()
            })
            .as_ref()
    }
}

impl Readings for Embedded {
    fn for_search(&self, text: &str) -> String {
        match detect::language(text) {
            // Han characters alone may be either language, and a title does not say which: both readings find it.
            Lang::Zh => {
                let chinese = zh::for_search(text);
                #[cfg(feature = "ja")]
                if let Some(japanese) = self.japanese() {
                    return format!("{} {chinese}", japanese.for_search(text)).trim().to_owned();
                }
                chinese
            }
            Lang::Ko => ko::for_search(text),
            #[cfg(feature = "ja")]
            Lang::Ja => self
                .japanese()
                .map(|japanese| japanese.for_search(text))
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn annotate(&self, doc: &mut LyricsDoc) {
        #[cfg(feature = "ja")]
        detect::annotate(doc, |line| {
            if let Some(japanese) = self.japanese() {
                japanese.annotate_line(line);
            }
        });
        #[cfg(not(feature = "ja"))]
        detect::annotate(doc, |_| {});
    }
}

#[cfg(test)]
mod tests {
    use au_lyrics::lrc::parse_lrc;

    use super::*;

    #[test]
    fn desktop_reads_chinese_and_korean_without_loading_japanese() {
        let readings = Embedded::default();
        assert_eq!(readings.for_search("신라"), "silla");
        assert_eq!(readings.for_search("plain"), "");
        let mut doc = parse_lrc("[lang:zh]\n银行\n독립");
        readings.annotate(&mut doc);
        assert_eq!(doc.lines[0].romanized.as_deref(), Some("yínháng"));
        assert_eq!(doc.lines[1].romanized.as_deref(), Some("dongnip"));
        #[cfg(feature = "ja-embedded")]
        assert!(readings.dictionary.get().is_none());
        assert!(readings.for_search("快乐").ends_with("kuaile"));
        #[cfg(feature = "ja-embedded")]
        assert_eq!(readings.for_search("東京"), "tokyo dongjing");
    }
}
