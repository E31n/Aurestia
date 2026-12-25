//! Never replay a gesture after a download. A cache miss prepares the next press.

use au_contracts::home::{Skin, SoundRef};
use au_store::media::MediaRepo;
use au_widgets::install::sha256_hex;

use crate::spine::EngineCx;

impl EngineCx {
    pub(crate) fn lobby_sound(&self, sound: SoundRef) {
        let Some(loader) = self.art_loader() else { return };
        let skin = self.slices.home.get().skin.clone();
        let own = self.clone();
        self.spawn(async move {
            let sound = match sound {
                SoundRef::Skin { name } => {
                    let Some(path) = skin_file(&own, &skin, &name).await else {
                        return;
                    };
                    SoundRef::File { path }
                }
                other => other,
            };
            if let SoundRef::Link { url } = &sound {
                let Ok(db) = own.db() else { return };
                let cached = MediaRepo::new(db.clone()).art(url).await.ok().flatten();
                let ready = match cached {
                    Some(entry) if entry.width == 0 && entry.bytes > 0 => own
                        .files
                        .read_at(&entry.path, 0, 1)
                        .await
                        .is_ok_and(|head| !head.is_empty()),
                    _ => false,
                };
                if !ready {
                    let _ = loader.sound(&sound).await;
                    return;
                }
            }
            if let Ok(path) = loader.sound(&sound).await {
                own.audio.sound(path, 1.0);
            }
        })
        .detach();
    }
}

async fn skin_file(cx: &EngineCx, skin: &Skin, name: &str) -> Option<String> {
    let file = skin.sfx.get(name)?.replace('\\', "/");
    let dirs = cx.platform.dirs();
    if skin.id.starts_with("user.") {
        return Some(format!("{}/skins/{}/{file}", dirs.data, skin.id));
    }
    let folder = skin.id.strip_prefix("aurestia.")?;
    let packed = au_theme::skin::packed_skins()
        .iter()
        .find(|entry| entry.folder == folder || entry.folder == skin.id)?;
    let bytes = packed.file(&file)?;
    let path = format!("{}/skin-sounds/{}", dirs.cache, sha256_hex(bytes));
    cx.files.write(&path, bytes.to_vec()).await.ok()?;
    Some(path)
}
