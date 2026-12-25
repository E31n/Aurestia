//! Commands are checked by the shell against the permission of the actual command.

use au_contracts::engine::NoticeLevel;
use au_contracts::home::Action;
use au_widgets::catalog;

use crate::spine::{EngineCx, notice};

pub(super) fn act(cx: &EngineCx, action: Action) {
    if action.name != "app.command"
        && let Some(grants) = &action.grants
        && !grants.contains(&catalog::needs(&action))
    {
        return;
    }
    match catalog::resolve(&action, cx.widget_data().as_ref()) {
        Ok(effect) => cx.widget_effect(effect),
        Err(_) => cx.notice(notice(NoticeLevel::Info, "home.unknown-action")),
    }
}
