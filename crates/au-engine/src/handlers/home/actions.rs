//! Commands are checked by the shell against the permission of the actual command.

use au_contracts::engine::{HomeIntent, Intent, NoticeLevel, UiRequest};
use au_contracts::home::Action;
use au_contracts::ids::PresetId;
use au_contracts::nav::Route;
use au_contracts::widget::Permission;

use crate::spine::{EngineCx, notice};

enum Target {
    Engine(Box<Intent>),
    Screen(UiRequest),
}

pub(super) fn act(cx: &EngineCx, action: Action) {
    let Some(result) = resolve(&action) else {
        cx.notice(notice(NoticeLevel::Info, "home.unknown-action"));
        return;
    };
    // These direct targets need do:app. Commands carry even an empty grant list to the shell.
    if !matches!(result, Target::Screen(UiRequest::Command { .. }))
        && let Some(grants) = &action.grants
        && !grants
            .iter()
            .any(|p| matches!(p, Permission::Do { area } if area == "app"))
    {
        return;
    }
    match result {
        Target::Engine(intent) => cx.dispatch(*intent),
        Target::Screen(request) => cx.request(request),
    }
}

// WGT-05 will supply catalog::resolve and catalog::needs. Until then accept only explicit
// destinations from the contract. Never deserialize arbitrary intents supplied by a pack.
fn resolve(action: &Action) -> Option<Target> {
    let args = action.args.as_object()?;
    match action.name.as_str() {
        "home.preset" => {
            let preset = PresetId(args.get("to")?.as_i64()?);
            Some(Target::Engine(Box::new(Intent::Home(HomeIntent::Apply { preset }))))
        }
        "app.open" if args.is_empty() => Some(Target::Screen(UiRequest::Raise)),
        "app.open" => {
            let route = Route {
                kind: serde_json::from_value(args.get("page")?.clone()).ok()?,
                id: serde_json::from_value(args.get("id").cloned().unwrap_or_default()).ok()?,
                text: serde_json::from_value(args.get("text").cloned().unwrap_or_default()).ok()?,
            };
            Some(Target::Screen(UiRequest::Open { route }))
        }
        "app.command" => {
            let id = args.get("id")?.as_str()?.trim();
            (!id.is_empty()).then(|| {
                Target::Screen(UiRequest::Command {
                    id: id.into(),
                    grants: action.grants.clone(),
                })
            })
        }
        _ => None,
    }
}
