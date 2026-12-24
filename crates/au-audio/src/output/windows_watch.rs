//! Windows endpoint notifications.

use std::sync::{LazyLock, Mutex};

use au_contracts::audio::OutputDevice;
use windows::Win32::Media::Audio;
use windows::Win32::System::Com;

use super::devices::{DeviceChange, device_key, publish_change};

static KNOWN_OUTPUTS: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static STARTED: LazyLock<()> = LazyLock::new(|| {
    // watch() has no Runtime; one OS thread owns COM for the process lifetime.
    let _ = std::thread::Builder::new()
        .name("au-audio-devices".to_owned())
        .spawn(run);
});

pub(crate) fn ensure_started() {
    let _started = &*STARTED;
}

pub(crate) fn remember_outputs(devices: &[OutputDevice]) {
    if let Ok(mut guard) = KNOWN_OUTPUTS.lock() {
        guard.clear();
        for device in devices {
            guard.push(device.key.clone());
        }
    }
}

fn forget(key: &str) -> bool {
    match KNOWN_OUTPUTS.lock() {
        Ok(mut guard) => {
            let before = guard.len();
            guard.retain(|known| known != key);
            guard.len() != before
        }
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            let before = guard.len();
            guard.retain(|known| known != key);
            guard.len() != before
        }
    }
}

fn is_known(key: &str) -> bool {
    match KNOWN_OUTPUTS.lock() {
        Ok(guard) => guard.iter().any(|known| known == key),
        Err(poisoned) => poisoned.into_inner().iter().any(|known| known == key),
    }
}

fn wide_string(pointer: &windows::core::PCWSTR) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: Windows supplies a valid NUL-terminated UTF-16 string for the callback duration.
    unsafe { pointer.to_string() }.ok()
}

fn run() {
    // SAFETY: COM is initialized for this dedicated watcher thread before the enumerator is created.
    let initialized = unsafe { Com::CoInitializeEx(None, Com::COINIT_MULTITHREADED) };
    if initialized.is_err() {
        return;
    }
    // SAFETY: COM is initialized above, and MMDeviceEnumerator is a valid class id.
    let enumerator = unsafe {
        Com::CoCreateInstance::<_, Audio::IMMDeviceEnumerator>(
            &Audio::MMDeviceEnumerator,
            None::<&windows::core::IUnknown>,
            Com::CLSCTX_ALL,
        )
    };
    let Ok(enumerator) = enumerator else {
        // SAFETY: Balances the successful CoInitializeEx above.
        unsafe { Com::CoUninitialize() };
        return;
    };
    drop(super::devices::devices());
    let client: Audio::IMMNotificationClient = DeviceNotifier.into();
    // SAFETY: Both COM objects are valid and outlive the registration on this thread.
    let registered = unsafe { enumerator.RegisterEndpointNotificationCallback(&client) };
    if registered.is_err() {
        drop(client);
        drop(enumerator);
        // SAFETY: Balances the successful CoInitializeEx above.
        unsafe { Com::CoUninitialize() };
        return;
    }
    loop {
        std::thread::park();
    }
}

#[windows::core::implement(Audio::IMMNotificationClient)]
struct DeviceNotifier;

impl Audio::IMMNotificationClient_Impl for DeviceNotifier_Impl {
    fn OnDeviceStateChanged(
        &self,
        pwstrdeviceid: &windows::core::PCWSTR,
        dwnewstate: Audio::DEVICE_STATE,
    ) -> windows::core::Result<()> {
        let Some(id) = wide_string(pwstrdeviceid) else {
            return Ok(());
        };
        let key = device_key("wasapi", &id);
        let unavailable = (dwnewstate.0
            & (Audio::DEVICE_STATE_DISABLED.0
                | Audio::DEVICE_STATE_NOTPRESENT.0
                | Audio::DEVICE_STATE_UNPLUGGED.0))
            != 0;
        if unavailable && forget(&key) {
            publish_change(DeviceChange::Lost(key));
        }
        publish_change(DeviceChange::Changed);
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &windows::core::PCWSTR) -> windows::core::Result<()> {
        publish_change(DeviceChange::Changed);
        Ok(())
    }

    fn OnDeviceRemoved(&self, pwstrdeviceid: &windows::core::PCWSTR) -> windows::core::Result<()> {
        let Some(id) = wide_string(pwstrdeviceid) else {
            publish_change(DeviceChange::Changed);
            return Ok(());
        };
        let key = device_key("wasapi", &id);
        if forget(&key) {
            publish_change(DeviceChange::Lost(key));
        }
        publish_change(DeviceChange::Changed);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: Audio::EDataFlow,
        role: Audio::ERole,
        pwstrdefaultdeviceid: &windows::core::PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == Audio::eRender && role == Audio::eConsole {
            if let Some(id) = wide_string(pwstrdefaultdeviceid)
                && !id.is_empty()
            {
                publish_change(DeviceChange::DefaultChanged(device_key("wasapi", &id)));
            }
            publish_change(DeviceChange::Changed);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        pwstrdeviceid: &windows::core::PCWSTR,
        _key: &windows::Win32::Foundation::PROPERTYKEY,
    ) -> windows::core::Result<()> {
        let Some(id) = wide_string(pwstrdeviceid) else {
            return Ok(());
        };
        let key = device_key("wasapi", &id);
        if is_known(&key) {
            publish_change(DeviceChange::Changed);
        }
        Ok(())
    }
}
