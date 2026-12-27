//! Settings.

const VISUAL_GRADIENT: &str = "visualizer.gradient";

mod about;
mod cache;
mod choices;
mod composites;
mod controls;
pub mod dictionaries;
pub(crate) mod fonts;
mod format;
mod info;
mod login;
mod pages;
mod plugins;
mod privacy;
mod shortcuts;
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
