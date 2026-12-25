//! What the app says, in the language of the user.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use gpui_kit::SharedString;
use unic_langid::LanguageIdentifier;

/// A value inside a text. Numbers choose the right plural.
pub use fluent_bundle::FluentValue as Value;

include!(concat!(env!("OUT_DIR"), "/texts.rs"));

/// The text for a key like `player.next`: the message `next` of `player.ftl`. Further dots are dashes in the file.
///
/// ```ignore
/// t!("player.next")
/// t!("library.songs", count = 12)
/// ```
#[macro_export]
macro_rules! t {
    ($key:expr) => {
        $crate::strings::text($key, &[])
    };
    ($key:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::strings::text($key, &[$((stringify!($name), $crate::strings::Value::from($value))),+])
    };
}

type Bundle = FluentBundle<&'static FluentResource>;

#[derive(Default)]
struct Texts {
    /// One per module, read when it is first needed.
    modules: BTreeMap<String, Bundle>,
    missing: BTreeSet<String>,
}

thread_local! {
    static HERE: RefCell<Texts> = RefCell::default();
}

/// What [`t!`](crate::t) calls. A key without a text is shown as it is, and named once in the log.
pub fn text(key: &str, args: &[(&'static str, Value<'_>)]) -> SharedString {
    HERE.with_borrow_mut(|texts| {
        texts.look_up(key, args).unwrap_or_else(|| {
            if texts.missing.insert(key.to_owned()) {
                tracing::warn!(key, "no text for this key");
            }
            key.to_owned().into()
        })
    })
}

/// The text of a notice. All its values are texts.
pub fn notice(key: &str, args: &BTreeMap<String, String>) -> SharedString {
    HERE.with_borrow_mut(|texts| {
        let args: Vec<_> = args
            .iter()
            .map(|(name, value)| (name.as_str(), Value::from(value.as_str())))
            .collect();
        texts.look_up(key, &args).unwrap_or_else(|| key.to_owned().into())
    })
}

/// The languages with a name in `kit.ftl`: what lyrics can be translated into.
pub const LANGUAGES: [&str; 42] = [
    "ar", "bn", "ca", "cs", "da", "de", "el", "en", "es", "fa", "fi", "fr", "gu", "he", "hi", "hu", "id", "it", "ja",
    "kn", "ko", "ml", "mr", "ms", "nl", "no", "pa", "pl", "pt", "pt-BR", "ro", "ru", "sv", "ta", "te", "th", "tr",
    "uk", "ur", "vi", "zh", "zh-TW",
];

/// The name of a language, and for one of its forms that has no name, that of the language itself.
pub fn language(tag: &str) -> SharedString {
    let name = text("kit.language", &[("tag", Value::from(tag))]);
    match tag.split_once('-') {
        Some((base, _)) if name == tag => text("kit.language", &[("tag", Value::from(base.to_ascii_lowercase()))]),
        _ => name,
    }
}

/// The button of a notice: the message `<name>-action` beside its text. `None` when it has no word of its own.
pub fn notice_action(key: &str) -> Option<SharedString> {
    HERE.with_borrow_mut(|texts| texts.look_up(&format!("{key}-action"), &[]))
}

impl Texts {
    fn look_up(&mut self, key: &str, args: &[(&str, Value<'_>)]) -> Option<SharedString> {
        let (module, message) = key.split_once('.')?;
        if !self.modules.contains_key(module) {
            self.modules.insert(module.to_owned(), read(module));
        }
        let bundle = self.modules.get(module)?;
        let pattern = bundle.get_message(&message.replace('.', "-"))?.value()?;
        let args: FluentArgs<'_> = args.iter().cloned().collect();
        let mut problems = Vec::new();
        let text = bundle.format_pattern(pattern, Some(&args), &mut problems).into_owned();
        if !problems.is_empty() && self.missing.insert(key.to_owned()) {
            tracing::warn!(key, ?problems, "this text could not be filled in completely");
        }
        Some(text.into())
    }
}

fn read(module: &str) -> Bundle {
    let mut bundle = FluentBundle::new(vec!["en".parse::<LanguageIdentifier>().unwrap_or_default()]);
    // The marks around values would be drawn by some fonts.
    bundle.set_use_isolating(false);
    for (_, source) in TEXTS.iter().filter(|(name, _)| *name == module) {
        let resource = FluentResource::try_new((*source).to_owned()).unwrap_or_else(|(readable, problems)| {
            tracing::error!(module, ?problems, "a text file has mistakes");
            readable
        });
        // Texts live as long as the program, and there is a fixed number of files.
        if let Err(problems) = bundle.add_resource(&*Box::leak(Box::new(resource))) {
            tracing::error!(module, ?problems, "two texts have the same name");
        }
    }
    bundle
}
