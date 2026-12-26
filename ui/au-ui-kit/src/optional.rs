//! A small in-memory snapshot of optional content. Rendering never touches disk or the network.
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use au_contracts::rt::BoxFut;
use gpui_kit::component::button::Button;
use gpui_kit::{App, Global, SharedString};

use crate::controls::{ButtonVariants as _, Disableable as _, Sizable as _, button};
use crate::t;

struct Item {
    bytes: u64,
    local: bool,
    path: Option<PathBuf>,
    busy: bool,
    failed: bool,
}

type Install = dyn Fn(String) -> BoxFut<'static, Option<PathBuf>>;

struct Packs {
    items: HashMap<String, Item>,
    install: Rc<Install>,
}

impl Global for Packs {}

pub fn init(
    items: impl Iterator<Item = (String, u64, bool, Option<PathBuf>)>,
    install: impl Fn(String) -> BoxFut<'static, Option<PathBuf>> + 'static,
    cx: &mut App,
) {
    let items = items
        .map(|(key, bytes, local, path)| {
            (
                key,
                Item {
                    bytes,
                    local,
                    path,
                    busy: false,
                    failed: false,
                },
            )
        })
        .collect();
    cx.set_global(Packs {
        items,
        install: Rc::new(install),
    });
}

pub fn available(key: &str, cx: &App) -> bool {
    cx.try_global::<Packs>()
        .is_some_and(|packs| packs.items.contains_key(key))
}

pub fn installed(key: &str, cx: &App) -> Option<PathBuf> {
    cx.try_global::<Packs>()?.items.get(key)?.path.clone()
}

pub fn install_button(key: &str, cx: &App) -> Option<Button> {
    let item = cx.try_global::<Packs>()?.items.get(key)?;
    let size = format!("{:.2}", item.bytes as f64 / 1e6);
    let label: SharedString = if item.path.is_some() {
        t!("kit.pack-installed")
    } else if item.busy {
        t!("kit.pack-busy")
    } else if item.failed {
        t!("kit.pack-retry", size = size.as_str())
    } else if key == "ja" {
        if item.local {
            t!("kit.pack-install", size = size.as_str())
        } else {
            t!("kit.pack-download", size = size.as_str())
        }
    } else if item.local {
        t!("kit.pack-install-animation", size = size.as_str())
    } else {
        t!("kit.pack-download-animation", size = size.as_str())
    };
    let key = key.to_owned();
    Some(
        button(SharedString::from(format!("pack-{key}")), label)
            .small()
            .ghost()
            .disabled(item.busy || item.path.is_some())
            .on_click(move |_, _, cx| {
                let packs = cx.global_mut::<Packs>();
                let Some(item) = packs.items.get_mut(&key) else { return };
                if item.busy || item.path.is_some() {
                    return;
                }
                item.busy = true;
                let key = key.clone();
                let pending = (packs.install)(key.clone());
                cx.refresh_windows();
                cx.spawn(async move |cx| {
                    let path = pending.await;
                    cx.update(|cx| {
                        if let Some(item) = cx.global_mut::<Packs>().items.get_mut(&key) {
                            item.failed = path.is_none();
                            item.path = path;
                            item.busy = false;
                        }
                        cx.refresh_windows();
                    });
                })
                .detach();
            }),
    )
}
