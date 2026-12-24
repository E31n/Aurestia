//! Device names, stable keys, change events and enumeration.

use std::sync::LazyLock;

use au_contracts::audio::{OutputDevice, OutputKind};
use tokio::sync::broadcast;

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
use cpal::traits::{DeviceTrait, HostTrait};

use super::hash::sha256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceChange {
    Changed,
    Lost(String),
    DefaultChanged(String),
}

/// A stable, opaque key for a device. The raw identifier may contain a Bluetooth address.
pub fn device_key(host: &str, device_id: &str) -> String {
    let mut material = Vec::with_capacity(26 + host.len() + device_id.len());
    material.extend_from_slice(b"aurestia.audio.device.v1\0");
    for byte in host.bytes() {
        material.push(byte.to_ascii_lowercase());
    }
    material.push(0);
    material.extend_from_slice(device_id.as_bytes());
    let digest = sha256(&material);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut key = String::with_capacity(4 + digest.len() * 2);
    key.push_str("dev:");
    for byte in digest {
        key.push(HEX[(byte >> 4) as usize] as char);
        key.push(HEX[(byte & 0x0f) as usize] as char);
    }
    key
}

pub fn device_kind(name: &str) -> OutputKind {
    let lower = name.to_ascii_lowercase();
    if lower.contains("airpods")
        || lower.contains("bluetooth")
        || lower.contains("hands-free")
        || lower.contains("hands free")
        || lower.contains("wireless")
        || lower.contains("buds")
    {
        OutputKind::Bluetooth
    } else if lower.contains("hdmi") || lower.contains("displayport") || lower.contains("display audio") {
        OutputKind::Hdmi
    } else if lower.contains("usb") {
        OutputKind::Usb
    } else if lower.contains("chromecast") || lower.contains("google cast") || lower.contains("airplay") {
        OutputKind::Cast
    } else if lower.contains("headphone")
        || lower.contains("headset")
        || lower.contains("earphone")
        || lower.contains("earbud")
    {
        OutputKind::Headphones
    } else if lower.contains("speaker") {
        OutputKind::Speakers
    } else {
        OutputKind::Unknown
    }
}

/// What changed between two enumerations of the output devices.
pub fn diff_devices(previous: &[OutputDevice], current: &[OutputDevice]) -> Vec<DeviceChange> {
    let mut changes = Vec::new();
    for old in previous {
        if !current.iter().any(|device| device.key == old.key) {
            changes.push(DeviceChange::Lost(old.key.clone()));
        }
    }
    let old_default = previous
        .iter()
        .find(|device| device.is_default)
        .map(|device| device.key.as_str());
    let new_default = current
        .iter()
        .find(|device| device.is_default)
        .map(|device| device.key.as_str());
    if let Some(key) = new_default
        && old_default != new_default
    {
        changes.push(DeviceChange::DefaultChanged(key.to_owned()));
    }
    let added = current
        .iter()
        .any(|device| !previous.iter().any(|old| old.key == device.key));
    let modified = previous
        .iter()
        .any(|old| current.iter().find(|device| device.key == old.key) != Some(old));
    if added || modified || !changes.is_empty() {
        changes.push(DeviceChange::Changed);
    }
    changes
}

static CHANGES: LazyLock<broadcast::Sender<DeviceChange>> = LazyLock::new(|| broadcast::channel(64).0);

fn changes() -> &'static broadcast::Sender<DeviceChange> {
    &CHANGES
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub(crate) fn publish_change(change: DeviceChange) {
    let _ = changes().send(change);
}

/// Device changes as the operating system reports them.
pub fn watch() -> broadcast::Receiver<DeviceChange> {
    #[cfg(windows)]
    super::windows_watch::ensure_started();
    changes().subscribe()
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub fn device_key_for_id(id: &cpal::DeviceId) -> String {
    device_key(id.host().name(), id.id())
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub(crate) fn classify_cpal_device(name: &str, description: Option<&cpal::DeviceDescription>) -> OutputKind {
    let by_name = device_kind(name);
    if by_name != OutputKind::Unknown {
        return by_name;
    }
    let Some(description) = description else {
        return OutputKind::Unknown;
    };
    match description.interface_type() {
        cpal::InterfaceType::Bluetooth => OutputKind::Bluetooth,
        cpal::InterfaceType::Usb => OutputKind::Usb,
        cpal::InterfaceType::Hdmi | cpal::InterfaceType::DisplayPort => OutputKind::Hdmi,
        _ => match description.device_type() {
            cpal::DeviceType::Headphones | cpal::DeviceType::Headset => OutputKind::Headphones,
            cpal::DeviceType::Speaker => OutputKind::Speakers,
            _ => OutputKind::Unknown,
        },
    }
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
fn device_entry(device: &cpal::Device, default_key: Option<&str>) -> Option<OutputDevice> {
    let id = device.id().ok()?;
    let key = device_key_for_id(&id);
    let description = device.description().ok();
    let name = match &description {
        Some(description) => description.name().to_owned(),
        None => device.to_string(),
    };
    let kind = classify_cpal_device(&name, description.as_ref());
    let is_default = default_key == Some(key.as_str());
    let sample_rate_hz = device.default_output_config().ok().map(|config| config.sample_rate());
    Some(OutputDevice {
        key,
        name,
        kind,
        is_default,
        sample_rate_hz,
    })
}

/// The output devices there are now.
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub fn devices() -> Vec<OutputDevice> {
    let host = cpal::default_host();
    let default_device = host.default_output_device();
    let default_key = default_device
        .as_ref()
        .and_then(|device| device.id().ok())
        .map(|id| device_key_for_id(&id));
    let mut list = Vec::new();
    if let Ok(outputs) = host.output_devices() {
        for device in outputs {
            if let Some(entry) = device_entry(&device, default_key.as_deref())
                && !list.iter().any(|known: &OutputDevice| known.key == entry.key)
            {
                list.push(entry);
            }
        }
    }
    if let Some(default) = default_device.as_ref()
        && let Some(entry) = device_entry(default, default_key.as_deref())
        && !list.iter().any(|known| known.key == entry.key)
    {
        list.push(entry);
    }
    #[cfg(windows)]
    super::windows_watch::remember_outputs(&list);
    list
}

#[cfg(any(target_family = "wasm", target_os = "android"))]
pub fn devices() -> Vec<OutputDevice> {
    Vec::new()
}
