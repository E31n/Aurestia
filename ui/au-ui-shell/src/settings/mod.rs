//! Settings.

use au_ui_kit::GRADIENT_SETTING as VISUAL_GRADIENT;
use au_ui_kit::backdrop::ColorStyle;

const COLOR_STYLE: &str = ColorStyle::SETTING;

fn is_color_style(key: &SettingKey) -> bool {
    matches!(key, SettingKey::Ui(name) if name == COLOR_STYLE)
}

pub(crate) const SIDEBAR_DETAILS: &str = "sidebar.details";

pub(crate) fn sidebar_details(settings: &au_contracts::engine::SettingsSlice) -> bool {
    settings.ui::<bool>(SIDEBAR_DETAILS).unwrap_or(true)
}

mod about;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod backup;
mod cache;
mod choices;
mod composites;
mod controls;
pub mod dictionaries;
pub(crate) mod fonts;
mod format;
mod info;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub mod location;
mod login;
mod pages;
mod plugins;
mod privacy;
pub(crate) mod shortcuts;
pub mod updates;
mod view;

use au_contracts::engine::SettingKey;
use au_contracts::nav::RouteKind;
use au_ui_kit::{Control, Registry};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Settings, |_route, ui, window, cx| {
        view::SettingsView::new(ui, window, cx).into()
    });
    let desktop = reg.pages().iter().any(|page| page.id == "desktop");
    for mut page in pages::all() {
        if desktop {
            page.rows.retain(|row| {
                !matches!(
                    &row.control,
                    Control::Key(SettingKey::DesktopCloseAction | SettingKey::DiscordPresence)
                )
            });
        }
        reg.settings(page);
    }
}
