//! Colours of the app.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// `0xRRGGBBAA`, written `#RRGGBB` or `#RRGGBBAA`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgba(pub u32);

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 & 0xff {
            0xff => write!(f, "#{:06X}", self.0 >> 8),
            _ => write!(f, "#{:08X}", self.0),
        }
    }
}

impl FromStr for Rgba {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || format!("{text:?} is no colour. Write #RRGGBB or #RRGGBBAA");
        let digits = text
            .strip_prefix('#')
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(wrong)?;
        let number = u32::from_str_radix(digits, 16).map_err(|_| wrong())?;
        match digits.len() {
            6 => Ok(Self(number << 8 | 0xff)),
            8 => Ok(Self(number)),
            _ => Err(wrong()),
        }
    }
}

impl TryFrom<String> for Rgba {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Rgba> for String {
    fn from(colour: Rgba) -> Self {
        colour.to_string()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
    /// The background is exactly black.
    Amoled,
}

/// Every colour a screen may use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeTokens {
    pub background: Rgba,
    pub surface: Rgba,
    pub surface_raised: Rgba,
    pub overlay: Rgba,
    pub scrim: Rgba,
    pub border: Rgba,
    pub border_strong: Rgba,
    pub ink: Rgba,
    pub ink_muted: Rgba,
    pub ink_subtle: Rgba,
    pub accent: Rgba,
    pub accent_ink: Rgba,
    pub accent_soft: Rgba,
    /// Text and icons on `accent_soft`.
    pub accent_soft_ink: Rgba,
    pub positive: Rgba,
    pub warning: Rgba,
    pub danger: Rgba,
    pub focus: Rgba,
    pub selection: Rgba,
    pub lyric_active: Rgba,
    pub lyric_idle: Rgba,
    pub viz1: Rgba,
    pub viz2: Rgba,
    pub viz3: Rgba,
    /// Lies over the blurred cover behind a whole page.
    pub veil: Rgba,
    /// A frosted sheet over the blurred cover: navigation and bars.
    pub sheet: Rgba,
    /// A frosted sheet with much text on it: panels, menus and dialogs.
    pub sheet_strong: Rgba,
    /// The hairline around a sheet.
    pub sheet_edge: Rgba,
    /// Lies over whatever the pointer is on.
    pub hover: Rgba,
    /// Lies over whatever is held down.
    pub press: Rgba,
}
