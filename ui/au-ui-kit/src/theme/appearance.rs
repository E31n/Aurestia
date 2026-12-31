//! Resolve the shell's style against the latest engine theme and decoded cover.
use au_contracts::engine::{SettingKey, SettingsSlice, ThemeSlice};
use au_contracts::home::Accent;
use au_contracts::ids::CoverId;
use au_contracts::theme::ThemeMode;
use au_theme::palette::album::Album;
use au_theme::palette::visualizer::ColorStyle;
use au_theme::palette::{BRAND_SEED, Rgb};
use au_theme::tokens::{NEUTRAL_SEED, ResolvedMode};
use gpui_kit::App;

use super::{Colours, Tokens, apply, colour};

#[derive(Default)]
pub(super) struct Appearance {
    // Standalone views without shell preferences can still supply exact engine tokens.
    style: Option<ColorStyle>,
    theme: Option<ThemeSlice>,
    album: Option<Album>,
}

fn dark(theme: &ThemeSlice) -> bool {
    colour(theme.tokens.background).l < 0.5
}

impl Appearance {
    pub(super) fn set_theme(&mut self, theme: &ThemeSlice) {
        if self
            .theme
            .as_ref()
            .is_none_or(|old| old.backdrop != theme.backdrop || dark(old) != dark(theme))
        {
            self.album = None;
        }
        self.theme = Some(theme.clone());
    }

    pub(super) fn tokens(&self, theme: &ThemeSlice) -> Tokens {
        let Some(style) = self.style else {
            return Tokens::from(theme.tokens.as_ref());
        };
        let (style, source) = match theme.accent {
            Accent::Neutral => (ColorStyle::Mono, NEUTRAL_SEED),
            Accent::Fixed { color } => (style, Rgb::from_u32(color.0 >> 8)),
            _ => (style, self.album.map_or(BRAND_SEED, |album| album.source)),
        };
        let mode = match theme.mode {
            ThemeMode::Amoled => ResolvedMode::Amoled,
            _ if dark(theme) => ResolvedMode::Dark,
            _ => ResolvedMode::Light,
        };
        Tokens::from(&style.apply_to(*theme.tokens, source, mode, theme.contrast))
    }
}

impl Tokens {
    /// Settings and the shell must agree even before the first explicit global choice.
    pub fn preferred_style(settings: &SettingsSlice) -> ColorStyle {
        settings
            .ui(ColorStyle::SETTING)
            .or_else(|| {
                let old = settings.values.get(&SettingKey::Ui("visualizer".into()))?;
                let name = old.get("colorStyle")?.as_str()?;
                ColorStyle::ALL.into_iter().find(|style| style.name() == name)
            })
            .unwrap_or_default()
    }

    pub fn set_color_style(style: ColorStyle, cx: &mut App) {
        let appearance = &mut cx.global_mut::<Colours>().appearance;
        if appearance.style.replace(style) == Some(style) {
            return;
        }
        if let Some(theme) = appearance.theme.clone() {
            apply(&theme, cx);
        }
        cx.refresh_windows();
    }

    pub fn color_style(cx: &App) -> ColorStyle {
        let appearance = &cx.global::<Colours>().appearance;
        if appearance
            .theme
            .as_ref()
            .is_some_and(|theme| theme.accent == Accent::Neutral)
        {
            ColorStyle::Mono
        } else {
            appearance.style.unwrap_or_default()
        }
    }
}

pub(crate) fn album(cx: &App) -> Option<Album> {
    cx.global::<Colours>().appearance.album
}

pub(crate) fn set_album(cover: CoverId, album: Album, cx: &mut App) {
    let appearance = &mut cx.global_mut::<Colours>().appearance;
    let Some(theme) = appearance.theme.clone().filter(|theme| theme.backdrop == Some(cover)) else {
        return;
    };
    appearance.album = Some(album);
    if appearance.style.is_some() && theme.accent == Accent::Auto {
        apply(&theme, cx);
    }
}
