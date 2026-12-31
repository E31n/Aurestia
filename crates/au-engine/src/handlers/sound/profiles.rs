//! The player consults this in memory, in the same turn as an output change.
//! No file access or database work while the player has the lock.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::audio::{DspSettings, EqCurve, OutputDevice, OutputKind};
use au_contracts::engine::{DeviceProfile, EqProfile, Quality, SettingKey, SettingsSlice, SoundSlice};
use au_contracts::ids::EqProfileId;
use au_contracts::platform::Network;
use tokio::sync::Notify;

use crate::spine::Publishers;

#[derive(Default)]
pub(crate) struct Profiles {
    pub(in crate::handlers) writing: Arc<tokio::sync::Mutex<()>>,
    pub(super) wake: Notify,
    book: Mutex<Book>,
}

#[derive(Default)]
pub(super) struct Book {
    pub slices: Option<Arc<Publishers>>,
    pub sound: SoundSlice,
    pub default: DspSettings,
    pub default_eq: Option<EqProfileId>,
    // A slider edit need not be a named preset. It must never overwrite a shared preset.
    pub custom: BTreeMap<String, EqCurve>,
    pub output: Option<OutputDevice>,
    pub offered: BTreeSet<String>,
    pub pending: Pending,
    pub quality: Limits,
    pub shown: Limits,
}

#[derive(Default)]
pub(super) struct Pending {
    pub devices: BTreeSet<String>,
    pub curves: BTreeSet<String>,
    pub default: bool,
    pub offers: Vec<OutputDevice>,
    pub offered: bool,
    pub quality: bool,
}

pub(super) type Limits = [Quality; 2];

pub(super) fn limits(settings: &SettingsSlice) -> Limits {
    [settings.quality_wifi(), settings.quality_metered()]
}

pub(crate) fn cast(output: &OutputDevice) -> bool {
    output.kind == OutputKind::Cast || output.key.starts_with("cast:")
}

impl Profiles {
    pub(super) fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Both writers are held. Consume any earlier Set before merging the backup, so a
    /// pending device write will put back the restored defaults when it flushes.
    pub(crate) fn restore_settings(&self, slices: &Publishers, values: BTreeMap<SettingKey, serde_json::Value>) {
        let mut book = self.book();
        book.read_quality();
        let wifi = values.contains_key(&SettingKey::PlaybackQualityWifi);
        let metered = values.contains_key(&SettingKey::PlaybackQualityMetered);
        slices.settings.update(|settings| {
            Arc::make_mut(&mut settings.values).extend(values);
            if book.slices.is_none() {
                return;
            }
            // Omitted keys may still show a device limit. Keep their saved defaults.
            if wifi {
                book.quality[0] = settings.quality_wifi();
            }
            if metered {
                book.quality[1] = settings.quality_metered();
            }
            book.overlay_quality(settings);
        });
    }

    /// Also used when the session restores the last DSP, which might belong to another output.
    pub(crate) fn apply(&self, output: Option<&OutputDevice>, dsp: &mut DspSettings) {
        let mut book = self.book();
        if book.slices.is_none() {
            return;
        }
        if book.output.as_ref() != output {
            // A setting may have changed while the first device and EQ rows loaded.
            book.read_quality();
            book.output = output.cloned();
            // The first device has nothing to be different from, so only later ones are asked about.
            let others = !book.offered.is_empty() || !book.sound.devices.is_empty();
            if let Some(device) = output
                && book.current().is_none()
                && book.offered.insert(device.key.clone())
            {
                book.pending.offered = true;
                if others {
                    book.pending.offers.push(device.clone());
                }
            }
            book.show_quality();
        }
        let profile = book.current();
        dsp.volume = profile
            .and_then(|p| p.volume)
            .unwrap_or(book.default.volume)
            .clamp(0.0, 1.0);
        dsp.gain_mode = profile.and_then(|p| p.gain_mode).unwrap_or(book.default.gain_mode);
        dsp.eq = book.curve();
        book.publish();
        self.wake.notify_one();
    }

    /// Record an accepted change before the next input, even if the player publishes both in one slice.
    pub(crate) fn edited(&self, before: &DspSettings, after: &DspSettings) {
        let mut book = self.book();
        if book.slices.is_none()
            || (before.eq == after.eq && before.volume == after.volume && before.gain_mode == after.gain_mode)
        {
            return;
        }
        if before.eq != after.eq {
            let id = book.matching(after.eq.as_ref());
            book.set_eq(id, after.eq.clone());
        }
        if before.volume != after.volume || before.gain_mode != after.gain_mode {
            if let Some(profile) = book.current_mut() {
                if before.volume != after.volume {
                    profile.volume = Some(after.volume);
                }
                if before.gain_mode != after.gain_mode {
                    profile.gain_mode = Some(after.gain_mode);
                }
            } else {
                book.default.volume = after.volume;
                book.default.gain_mode = after.gain_mode;
                book.pending.default = true;
            }
        }
        book.publish();
        self.wake.notify_one();
    }
}

impl Book {
    pub fn current(&self) -> Option<&DeviceProfile> {
        let key = &self.output.as_ref()?.key;
        self.sound.devices.iter().find(|p| p.device == *key)
    }

    fn current_mut(&mut self) -> Option<&mut DeviceProfile> {
        let key = &self.output.as_ref()?.key;
        let device = self.sound.devices.iter_mut().find(|p| p.device == *key)?;
        self.pending.devices.insert(key.clone());
        Some(device)
    }

    pub fn preset(&self, id: EqProfileId) -> Option<&EqProfile> {
        self.sound.eq_profiles.iter().find(|p| p.id == id)
    }

    pub fn matching(&self, curve: Option<&EqCurve>) -> Option<EqProfileId> {
        let curve = curve?;
        self.sound.eq_profiles.iter().find(|p| p.curve == *curve).map(|p| p.id)
    }

    fn curve(&self) -> Option<EqCurve> {
        if self.output.as_ref().is_some_and(cast) {
            return None;
        }
        match self.current() {
            Some(p) => {
                p.eq.and_then(|id| self.preset(id).map(|eq| eq.curve.clone()))
                    .or_else(|| self.custom.get(&p.device).cloned())
            }
            None => self.default.eq.clone(),
        }
    }

    pub fn set_eq(&mut self, id: Option<EqProfileId>, curve: Option<EqCurve>) {
        if self.output.as_ref().is_some_and(cast) {
            return;
        }
        if let Some(device) = self.current_mut() {
            device.eq = id;
            let key = device.device.clone();
            self.pending.curves.insert(key.clone());
            self.custom.remove(&key);
            if let Some(curve) = curve.filter(|_| id.is_none()) {
                self.custom.insert(key, curve);
            }
        } else {
            self.default_eq = id;
            self.default.eq = curve;
            self.pending.default = true;
        }
        self.sound.active_eq = id;
    }

    pub fn publish(&mut self) {
        let active = if self.output.as_ref().is_some_and(cast) {
            None
        } else if let Some(device) = self.current() {
            device.eq
        } else {
            self.default_eq
        };
        self.sound.active_eq = active;
        if let Some(slices) = &self.slices {
            slices.sound.set(self.sound.clone());
        }
    }

    pub fn remember(&mut self, device: String, slices: &Publishers) {
        let play = slices.playback.get();
        let target = play.outputs.iter().find(|d| d.key == device);
        let local = !device.starts_with("cast:") && !target.is_some_and(cast);
        let eq = self.sound.active_eq.filter(|_| local);
        let curve = self.curve();
        self.custom.remove(&device);
        if local
            && eq.is_none()
            && let Some(curve) = curve
        {
            self.custom.insert(device.clone(), curve);
        }
        let slot = usize::from(slices.system.get().network == Network::Metered);
        let profile = DeviceProfile {
            name: target.map_or_else(|| device.clone(), |d| d.name.clone()),
            device: device.clone(),
            eq,
            gain_mode: Some(play.dsp.gain_mode),
            quality: Some(self.shown[slot]),
            volume: Some(play.dsp.volume),
        };
        self.pending.devices.insert(device.clone());
        self.pending.curves.insert(device.clone());
        self.sound.devices.retain(|p| p.device != device);
        self.sound.devices.push(profile);
        self.sound.devices.sort_by(|a, b| a.device.cmp(&b.device));
        self.show_quality();
    }

    /// The policy reads the settings slice. Overlay the device limit there, leaving both network
    /// defaults intact for the next output with no profile.
    pub fn show_quality(&mut self) {
        let Some(slices) = self.slices.clone() else { return };
        slices.settings.update(|settings| self.overlay_quality(settings));
    }

    fn overlay_quality(&mut self, settings: &mut SettingsSlice) {
        self.shown = self.current().and_then(|p| p.quality).map_or(self.quality, |q| [q; 2]);
        if limits(settings) != self.shown {
            let values = Arc::make_mut(&mut settings.values);
            values.insert(SettingKey::PlaybackQualityWifi, serde_json::json!(self.shown[0]));
            values.insert(SettingKey::PlaybackQualityMetered, serde_json::json!(self.shown[1]));
        }
    }

    pub fn read_quality(&mut self) {
        let Some(slices) = &self.slices else { return };
        let settings = slices.settings.get();
        let next = limits(&settings);
        if next == self.shown {
            return;
        }
        let slot = usize::from(next[0] == self.shown[0]);
        if let Some(profile) = self.current_mut() {
            profile.quality = Some(next[slot]);
            // Settings::Set has just written the change globally. It belongs to this device.
            self.pending.quality = true;
            self.show_quality();
            self.publish();
        } else {
            self.quality = next;
            self.shown = next;
        }
    }
}
