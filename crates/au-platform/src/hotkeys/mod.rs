//! Global bindings use the very same actions (including grants) as the lobby.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use au_contracts::engine::{EngineApi, SettingsSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Action;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::tray::{command, dispatch};

#[derive(Clone, Default)]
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

pub type Bindings = BTreeMap<String, Action>;

pub fn defaults() -> Bindings {
    BTreeMap::from([
        ("Ctrl+Alt+A".into(), Action::new("app.open")),
        ("Ctrl+Alt+Space".into(), command("play-pause")),
        ("Ctrl+Alt+Left".into(), command("previous")),
        ("Ctrl+Alt+Right".into(), command("next")),
        ("Ctrl+Alt+M".into(), command("mini-player")),
    ])
}

pub fn from_settings(settings: &SettingsSlice) -> Bindings {
    settings.ui("desktop.shortcuts").unwrap_or_else(defaults)
}

pub fn bindings(engine: &dyn EngineApi) -> Bindings {
    from_settings(&engine.slices().settings.borrow())
}

/// Compare native IDs so modifier order, casing and aliases cannot hide a duplicate.
fn validate(chord: &str, others: &Bindings) -> Result<HotKey, CoreError> {
    let key = chord
        .parse::<HotKey>()
        .map_err(|_| CoreError::new(ErrorCode::InvalidInput, chord.to_owned()))?;
    if others
        .keys()
        .any(|s| s.parse::<HotKey>().is_ok_and(|other| other.id() == key.id()))
    {
        return Err(CoreError::new(ErrorCode::Conflict, chord.to_owned()));
    }
    Ok(key)
}

impl Shortcuts {
    fn replace(
        &mut self,
        bindings: Bindings,
        mut register: impl FnMut(HotKey) -> bool,
        mut unregister: impl FnMut(HotKey),
    ) -> Vec<CoreError> {
        let mut next = Self::default();
        let errors = next.bind(bindings, |key| self.0.contains_key(&key.id()) || register(key));
        for (id, (key, _)) in &self.0 {
            if !next.0.contains_key(id) {
                unregister(*key);
            }
        }
        *self = next;
        errors
    }
}

struct Target {
    engine: Weak<dyn EngineApi>,
    shortcuts: Mutex<Shortcuts>,
}

// global-hotkey installs one handler per process. The desktop event loop may take
// ownership before the tray starts. Standalone tray hosts use their own event loop.
static TARGET: Mutex<Weak<Target>> = Mutex::new(Weak::new());

fn pressed(event: GlobalHotKeyEvent) {
    if event.state() != HotKeyState::Pressed {
        return;
    }
    let Some(target) = TARGET.lock().unwrap_or_else(|e| e.into_inner()).upgrade() else {
        return;
    };
    let action = target
        .shortcuts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .action(event.id())
        .cloned();
    if let (Some(engine), Some(action)) = (target.engine.upgrade(), action) {
        dispatch(engine.as_ref(), action);
    }
}

pub struct Registered {
    manager: GlobalHotKeyManager,
    target: Arc<Target>,
}

impl Registered {
    /// Must be created, updated and dropped on the native event loop.
    pub fn start(engine: &Arc<dyn EngineApi>) -> Result<Option<Self>, CoreError> {
        let mut active = TARGET.lock().unwrap_or_else(|e| e.into_inner());
        if active.upgrade().is_some() {
            return Ok(None);
        }
        let manager =
            GlobalHotKeyManager::new().map_err(|_| CoreError::new(ErrorCode::Unsupported, "global shortcuts"))?;
        let target = Arc::new(Target {
            engine: Arc::downgrade(engine),
            shortcuts: Mutex::default(),
        });
        *active = Arc::downgrade(&target);
        GlobalHotKeyEvent::set_event_handler(Some(pressed));
        Ok(Some(Self { manager, target }))
    }

    pub(crate) fn register(engine: &Arc<dyn EngineApi>) -> (Option<Self>, Vec<CoreError>) {
        match Self::start(engine) {
            Ok(Some(keys)) => {
                let errors = keys.apply(bindings(engine.as_ref()));
                (Some(keys), errors)
            }
            Ok(None) => (None, vec![]),
            Err(error) => (None, vec![error]),
        }
    }

    /// Probe a new key before replacing a working setting. Registration can still
    /// fail later if another application takes the key while the store writes.
    pub fn check(&self, chord: &str, others: &Bindings) -> Result<(), CoreError> {
        let key = validate(chord, others)?;
        if self
            .target
            .shortcuts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .action(key.id())
            .is_some()
        {
            return Ok(());
        }
        self.manager
            .register(key)
            .map_err(|_| CoreError::new(ErrorCode::Conflict, chord))?;
        self.manager
            .unregister(key)
            .map_err(|_| CoreError::new(ErrorCode::Unsupported, chord))
    }

    pub fn apply(&self, bindings: Bindings) -> Vec<CoreError> {
        // X11 registration waits for the same thread that delivers key events.
        // Never hold the handler's lock while calling into the native manager.
        let mut next = self.target.shortcuts.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let errors = next.replace(
            bindings,
            |key| self.manager.register(key).is_ok(),
            |key| {
                let _ = self.manager.unregister(key);
            },
        );
        *self.target.shortcuts.lock().unwrap_or_else(|e| e.into_inner()) = next;
        errors
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        self.apply(Bindings::new());
    }
}

#[cfg(test)]
mod tests;
