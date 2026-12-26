//! A host may ship the built Lindera files separately. No dictionary traffic on
//! startup, and no dictionary data in the empty page or in the audio worker.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::library::Readings;
use au_contracts::lyrics::LyricsDoc;
use au_contracts::platform::Service;
use au_lyrics::detect::{self, Lang};
use au_lyrics::ja::{DictSource, DictionaryFiles, Japanese};
use au_lyrics::{ko, zh};
use au_net::http::{Net, NetConfig, Request};
use au_platform::web::WebRuntime;
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[wasm_bindgen(js_namespace = Aurestia)]
extern "C" {
    fn dictionary() -> String;
}

pub fn optional() -> Option<Arc<dyn Readings>> {
    let info: Value = serde_json::from_str(&dictionary()).ok()?;
    if info["files"].as_object()?.is_empty() {
        return None;
    }
    let base = Url::parse(info["base"].as_str()?).ok()?.join("/optional/ja/").ok()?;
    let pack = Pack { base, info };
    Some(Arc::new(Languages {
        pack: RefCell::new(Some(pack)),
        japanese: Rc::default(),
    }))
}

struct Pack {
    base: Url,
    info: Value,
}

impl Pack {
    async fn load(&self) -> Option<Japanese> {
        let net = Net::new(NetConfig::new(), Arc::new(WebRuntime));
        let files = DictionaryFiles {
            metadata: self.file(&net, "metadata.json").await?,
            char_def: self.file(&net, "char_def.bin").await?,
            unk: self.file(&net, "unk.bin").await?,
            trie: self.file(&net, "dict.trie").await?,
            vals_idx: self.file(&net, "dict.valsidx").await?,
            vals: self.file(&net, "dict.vals").await?,
            words_idx: self.file(&net, "dict.wordsidx").await?,
            words: self.file(&net, "dict.words").await?,
            matrix: self.file(&net, "matrix.mtx").await?,
        };
        Japanese::load(DictSource::Files(Box::new(files))).ok()
    }

    async fn file(&self, net: &Net, name: &str) -> Option<Vec<u8>> {
        let hash: [u8; 32] = serde_json::from_value(self.info["files"][name].clone()).ok()?;
        let mut request = Request::get(self.base.join(name).ok()?, Service::Assets);
        request.max_bytes = Some(128 << 20);
        request.timeout_ms = 90_000;
        let bytes = net.send(request).await.ok()?.body;
        (Sha256::digest(&bytes)[..] == hash).then_some(bytes)
    }
}

struct Languages {
    pack: RefCell<Option<Pack>>,
    japanese: Rc<OnceCell<Japanese>>,
}

impl Languages {
    fn japanese(&self) -> Option<&Japanese> {
        if let Some(pack) = self.pack.take() {
            let dictionary = self.japanese.clone();
            spawn_local(async move {
                if let Some(loaded) = pack.load().await {
                    let _ = dictionary.set(loaded);
                } else {
                    tracing::warn!("Japanese readings unavailable");
                }
            });
        }
        self.japanese.get()
    }
}

impl Readings for Languages {
    fn for_search(&self, text: &str) -> String {
        match detect::language(text) {
            Lang::Ja => self
                .japanese()
                .map(|reader| reader.for_search(text))
                .unwrap_or_default(),
            Lang::Zh => {
                let chinese = zh::for_search(text);
                if let Some(reader) = self.japanese() {
                    return format!("{} {chinese}", reader.for_search(text)).trim().to_owned();
                }
                chinese
            }
            Lang::Ko => ko::for_search(text),
            Lang::Other => String::new(),
        }
    }

    fn annotate(&self, doc: &mut LyricsDoc) {
        detect::annotate(doc, |line| {
            if let Some(reader) = self.japanese() {
                reader.annotate_line(line);
            }
        });
    }
}
