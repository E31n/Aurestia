//! Desktop readings. Only Japanese needs a dictionary.

#[cfg(feature = "ja")]
use std::sync::Arc;
#[cfg(feature = "ja-embedded")]
use std::sync::OnceLock;
#[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
use std::sync::RwLock;

use au_contracts::library::Readings;
use au_contracts::lyrics::LyricsDoc;
use au_lyrics::detect::{self, Lang};
#[cfg(feature = "ja-embedded")]
use au_lyrics::ja::DictSource;
#[cfg(feature = "ja")]
use au_lyrics::ja::Japanese;
use au_lyrics::{ko, zh};

#[derive(Default)]
pub(crate) struct Embedded {
    #[cfg(feature = "ja-embedded")]
    dictionary: OnceLock<Option<Arc<Japanese>>>,
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    selected: RwLock<Option<Arc<Japanese>>>,
}

impl Embedded {
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    pub(crate) fn select(&self, next: Option<Arc<Japanese>>) {
        *self.selected.write().unwrap_or_else(|e| e.into_inner()) = next;
    }

    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    pub(crate) fn japanese(&self) -> Option<Arc<Japanese>> {
        self.selected.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[cfg(feature = "ja-embedded")]
    fn japanese(&self) -> Option<Arc<Japanese>> {
        self.dictionary
            .get_or_init(|| Japanese::load(DictSource::Embedded).ok().map(Arc::new))
            .clone()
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
        let selected = self.japanese();
        #[cfg(feature = "ja")]
        detect::annotate(doc, |line| {
            if let Some(japanese) = &selected {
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
