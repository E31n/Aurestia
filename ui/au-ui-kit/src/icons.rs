//! The pictures on buttons and tiles: the filled ones of the set Solar, and a few of our own in the same manner.

use std::borrow::Cow;

use gpui_kit::assets::IconNamed;
use gpui_kit::private::anyhow::Result;
use gpui_kit::{AssetSource, SharedString};

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// What the controls of the library ask for, and what they get. The same name in both sets needs no line here.
const LIBRARY: &[(&str, &str)] = &[
    ("ban", "forbidden-circle"),
    ("book-open", "book-2"),
    ("chevron-down", "alt-arrow-down"),
    ("chevron-left", "alt-arrow-left"),
    ("chevron-right", "alt-arrow-right"),
    ("chevron-up", "alt-arrow-up"),
    ("circle-check", "check-circle"),
    ("circle-x", "close-circle"),
    ("delete", "backspace"),
    ("ellipsis", "menu-dots"),
    ("ellipsis-vertical", "menu-dots-vertical"),
    ("external-link", "square-top-up"),
    ("info", "info-circle"),
    ("plus", "add"),
    ("refresh-cw", "refresh"),
    ("triangle-alert", "danger-triangle"),
    ("undo-2", "undo-left"),
];

impl IconName {
    /// All of them by name, for somebody who chooses one.
    pub fn all() -> &'static [Self] {
        &ALL
    }

    /// `music-note` for `MusicNote`. Layouts and widgets keep this name.
    pub fn name(self) -> &'static str {
        NAMES.get(self as usize).copied().unwrap_or_default()
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let place = NAMES.binary_search(&name).ok()?;
        ALL.get(place).copied()
    }

    fn picture(self) -> &'static str {
        let place = self as usize;
        let begin = place
            .checked_sub(1)
            .and_then(|before| ENDS.get(before))
            .copied()
            .unwrap_or(0);
        let end = ENDS.get(place).copied().unwrap_or(begin);
        PICTURES.get(begin..end).unwrap_or_default()
    }
}

impl IconNamed for IconName {
    fn path(self) -> SharedString {
        format!("icons/{}.svg", self.name()).into()
    }
}

/// The buttons of the window, and what a control of the library may still need.
#[cfg(not(target_family = "wasm"))]
fn the_library(path: &str) -> Result<Option<Cow<'static, [u8]>>> {
    gpui_kit::assets::Assets.load(path)
}

/// Nothing: it would ask a server of somebody else.
#[cfg(target_family = "wasm")]
fn the_library(path: &str) -> Result<Option<Cow<'static, [u8]>>> {
    tracing::debug!(path, "there is no such icon");
    Ok(None)
}

/// Where the app gets its pictures from. Every window needs it: `application().with_assets(Assets)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let asked = path.strip_prefix("icons/").and_then(|name| name.strip_suffix(".svg"));
        let name = asked.map(|asked| {
            let ours = LIBRARY.iter().find(|(library, _)| *library == asked);
            ours.map_or(asked, |(_, ours)| *ours)
        });
        if let Some(icon) = name.and_then(IconName::from_name) {
            let picture = icon.picture();
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">{picture}</svg>"#
            );
            return Ok(Some(Cow::Owned(svg.into_bytes())));
        }
        the_library(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let ours = NAMES.iter().map(|name| SharedString::from(format!("icons/{name}.svg")));
        Ok(ours.filter(|name| name.starts_with(path)).collect())
    }
}
