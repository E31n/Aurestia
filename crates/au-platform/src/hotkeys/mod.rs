//! Global bindings use the very same actions (including grants) as the lobby.

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::engine::EngineApi;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Action;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::tray::{command, dispatch};

#[derive(Default)]
pub struct Shortcuts(BTreeMap<u32, (HotKey, Action)>);

impl Shortcuts {
    /// Keep every successful registration, including the first spelling of a repeated chord.
    pub fn bind(
        &mut self,
        bindings: impl IntoIterator<Item = (String, Action)>,
        mut register: impl FnMut(HotKey) -> bool,
    ) -> Vec<CoreError> {
        let mut errors = Vec::new();
        for (chord, action) in bindings {
            let Ok(key) = chord.parse::<HotKey>() else {
                errors.push(CoreError::new(ErrorCode::InvalidInput, chord));
                continue;
            };
            if self.0.contains_key(&key.id()) || !register(key) {
                errors.push(CoreError::new(ErrorCode::Conflict, chord));
                continue;
            }
            self.0.insert(key.id(), (key, action));
        }
        errors
    }

    pub fn action(&self, id: u32) -> Option<&Action> {
        self.0.get(&id).map(|(_, action)| action)
    }
}

pub(crate) struct Registered {
    manager: GlobalHotKeyManager,
    shortcuts: Arc<Shortcuts>,
}

pub fn bindings(engine: &dyn EngineApi) -> BTreeMap<String, Action> {
    engine
        .slices()
        .settings
        .borrow()
        .ui::<BTreeMap<String, Action>>("desktop.shortcuts")
        .unwrap_or_else(|| {
            BTreeMap::from([
                ("Ctrl+Alt+A".into(), Action::new("app.open")),
                ("Ctrl+Alt+Space".into(), command("play-pause")),
                ("Ctrl+Alt+Left".into(), command("previous")),
                ("Ctrl+Alt+Right".into(), command("next")),
                ("Ctrl+Alt+M".into(), command("mini-player")),
            ])
        })
}

impl Registered {
    pub(crate) fn register(engine: &Arc<dyn EngineApi>) -> (Option<Self>, Vec<CoreError>) {
        let bindings = bindings(engine.as_ref());
        let Ok(manager) = GlobalHotKeyManager::new() else {
            return (None, vec![CoreError::new(ErrorCode::Unsupported, "global shortcuts")]);
        };
        let mut shortcuts = Shortcuts::default();
        let errors = shortcuts.bind(bindings, |key| manager.register(key).is_ok());
        let shortcuts = Arc::new(shortcuts);
        // This library installs a process-wide handler once. Leave no player or active binding behind.
        let keys = Arc::downgrade(&shortcuts);
        let engine = Arc::downgrade(engine);
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed
                && let Some(engine) = engine.upgrade()
                && let Some(keys) = keys.upgrade()
                && let Some(action) = keys.action(event.id())
            {
                dispatch(engine.as_ref(), action.clone());
            }
        }));
        (Some(Self { manager, shortcuts }), errors)
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        for (key, _) in self.shortcuts.0.values() {
            let _ = self.manager.unregister(*key);
        }
    }
}
