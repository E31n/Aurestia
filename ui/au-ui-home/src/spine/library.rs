//! Optional local L2D folder lookup. Reads `manifest.json` (when present) or
//! matching subfolders inside the user-configured `home.l2d_dir` setting off the
//! UI thread. Never fetches from the network and never modifies preset documents.
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use au_contracts::engine::{SettingKey, SettingsSlice};
use au_contracts::home::ArtRef;
use gpui_kit::App;
use serde::Deserialize;
use serde_json::Value;

use super::pack;

const SETTING: &str = "home.l2d_dir";
const MAX_MANIFEST: u64 = 4 << 20;

#[derive(Default)]
struct Index {
    root: PathBuf,
    models: HashMap<String, PathBuf>,
}

#[derive(Default)]
struct Cache {
    dir: Option<String>,
    loading: bool,
    index: Option<Arc<Index>>,
}

#[derive(Deserialize)]
struct Manifest {
    models: HashMap<String, String>,
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}

fn configured_dir(settings: &SettingsSlice) -> Option<String> {
    let key = SettingKey::Ui(SETTING.into());
    match settings.values.get(&key) {
        Some(Value::String(dir)) => {
            let trimmed = dir.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        _ => None,
    }
}

fn load_index(dir: &Path) -> Option<Index> {
    let root = dir.canonicalize().ok()?;
    if !root.is_dir() {
        return None;
    }
    let mut index = Index {
        root: root.clone(),
        models: HashMap::new(),
    };
    let manifest_path = root.join("manifest.json");
    if manifest_path.is_file()
        && let Some(bytes) = pack::read(&manifest_path, MAX_MANIFEST)
        && let Ok(manifest) = serde_json::from_slice::<Manifest>(&bytes)
    {
        for (skin_id, rel) in manifest.models {
            if let Some(path) = safe_join(&root, &rel)
                && path.is_file()
            {
                index.models.insert(skin_id.to_ascii_lowercase(), path);
            }
        }
    }
    Some(index)
}

fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.contains(['\\', ':']) {
        return None;
    }
    let path = Path::new(rel);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let joined = root.join(path).canonicalize().ok()?;
    joined.starts_with(root).then_some(joined)
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Extracts the normalized outfit label (e.g. `"kal'tsit - remnant"`) from a
/// skin-asset link URL. Returns `None` for arbitrary URLs or local files.
fn skin_label(art: &ArtRef) -> Option<String> {
    let ArtRef::Link { url, .. } = art else {
        return None;
    };
    if !url.contains("/arkpedia-skin-assets") {
        return None;
    }
    let file = url.rsplit('/').next()?;
    let file = file.split(['?', '#']).next()?;
    let decoded = percent_decode(file)?;
    let stem = decoded
        .strip_suffix(".webp")
        .or_else(|| decoded.strip_suffix(".WEBP"))
        .unwrap_or(&decoded);
    let label = stem.trim().to_ascii_lowercase();
    (!label.is_empty()).then_some(label)
}

/// Maps verified outfit labels to manifest skin IDs. Only confirmed IDs appear
/// here; Base portraits of operators with dynamic Elite 2 art map to `#2`.
fn skin_ids(label: &str) -> &'static [&'static str] {
    match label {
        "amiya (medic) - solo around the world" => &["char_1037_amiya3@sale#13"],
        "ines - under the flaming dome" => &["char_4087_ines@boc#8"],
        "kal'tsit - remnant" => &["char_003_kalts@boc#6"],
        "lappland the decadenza - base" | "lappland the decadenza - elite 2" => &["char_1038_whitw2#2"],
        "phantom - focus" => &["char_250_phatom@sale#4"],
        "rosmontis - an airy dream" => &["char_391_rosmon@sale#16"],
        "rosmontis - become anew" => &["char_391_rosmon@epoque#17"],
        "rosmontis - elite 2" => &["char_391_rosmon#2"],
        "shu - base" | "shu - elite 2" => &["char_2025_shu#2"],
        "silverash the reignfrost - base" | "silverash the reignfrost - elite 2" => &["char_1045_svash2#2"],
        "skadi the corrupting heart - base" | "skadi the corrupting heart - elite 2" => &["char_1012_skadi2#2"],
        "virtuosa - base" | "virtuosa - elite 2" => &["char_245_cello#2"],
        _ => &[],
    }
}

fn resolve_in(index: &Index, art: &ArtRef) -> Option<PathBuf> {
    let label = skin_label(art)?;
    for id in skin_ids(&label) {
        if let Some(model_json) = index.models.get(*id)
            && let Some(skeleton) = pack::skeleton_path(model_json)
        {
            return Some(skeleton);
        }
    }
    // Also support standalone folders named after the outfit directly inside the root.
    if !label.contains(['/', '\\', ':', '\0']) && label != "." && label != ".." {
        let candidate = index.root.join(&label);
        if candidate.is_dir()
            && let Ok(canon) = candidate.canonicalize()
            && canon.starts_with(&index.root)
        {
            let model_json = canon.join("model.json");
            if let Some(skeleton) = pack::skeleton_path(&model_json) {
                return Some(skeleton);
            }
        }
    }
    None
}

/// Returns the matched local skeleton path for `art` when `home.l2d_dir` is set.
/// Indexing runs once per configured directory on the background executor and
/// refreshes the window when ready.
pub(crate) fn lookup(art: Option<&ArtRef>, settings: &SettingsSlice, cx: &mut App) -> Option<String> {
    let art = art?;
    skin_label(art)?;
    let dir = configured_dir(settings)?;
    let ready = {
        let mut guard = cache().lock().ok()?;
        if guard.dir.as_deref() == Some(dir.as_str()) {
            guard.index.clone()
        } else {
            guard.dir = Some(dir.clone());
            guard.loading = true;
            guard.index = None;
            let requested = dir.clone();
            cx.spawn(async move |cx| {
                let loaded = cx
                    .background_executor()
                    .spawn(async move { load_index(Path::new(&requested)).map(Arc::new) })
                    .await;
                if let Ok(mut guard) = cache().lock()
                    && guard.dir.as_deref() == Some(dir.as_str())
                {
                    guard.index = loaded;
                    guard.loading = false;
                }
                cx.refresh();
            })
            .detach();
            None
        }
    }?;
    let path = resolve_in(&ready, art)?;
    path.into_os_string().into_string().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn link(path: &str) -> ArtRef {
        ArtRef::Link {
            url: format!(
                "https://cdn.jsdelivr.net/gh/arkpedia/arkpedia-skin-assets@2de60c2701a4f3b6a32850028e6f91222add5505/{path}.webp"
            ),
            fallback: "muse-01".into(),
        }
    }

    #[test]
    fn percent_decodes_and_maps_verified_presets_only() {
        assert_eq!(
            skin_label(&link("six-star-skins/Kal%27tsit%20-%20Remnant")).as_deref(),
            Some("kal'tsit - remnant")
        );
        assert_eq!(
            skin_label(&link("six-star-skins/M%C5%82ynar%20-%20Base")).as_deref(),
            Some("młynar - base")
        );
        assert_eq!(skin_ids("kal'tsit - remnant"), ["char_003_kalts@boc#6"]);
        assert_eq!(skin_ids("ines - under the flaming dome"), ["char_4087_ines@boc#8"]);
        assert_eq!(
            skin_ids("amiya (medic) - solo around the world"),
            ["char_1037_amiya3@sale#13"]
        );
        assert_eq!(skin_ids("rosmontis - an airy dream"), ["char_391_rosmon@sale#16"]);
        assert_eq!(skin_ids("phantom - focus"), ["char_250_phatom@sale#4"]);
        for unmapped in [
            "skadi - base",
            "zima the raging tide - base",
            "aphrissa - base",
            "dorothy - base",
        ] {
            assert!(skin_ids(unmapped).is_empty(), "should not map {unmapped}");
        }
    }

    #[test]
    fn manifest_resolves_inside_root_and_rejects_traversal() {
        let root = std::env::temp_dir().join(format!("aurestia-l2d-lib-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let good = root.join("models/char_003_kalts_boc_6/abc");
        let outside = std::env::temp_dir().join(format!("aurestia-l2d-out-{}", std::process::id()));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&good).expect("good dir");
        fs::create_dir_all(&outside).expect("outside dir");
        fs::write(good.join("skeleton.skel"), b"stub").expect("skel");
        fs::write(
            good.join("model.json"),
            r#"{"skeleton":{"file":"skeleton.skel"},"premultipliedAlpha":true}"#,
        )
        .expect("model.json");
        fs::write(outside.join("skeleton.skel"), b"evil").expect("outside skel");
        fs::write(
            outside.join("model.json"),
            r#"{"skeleton":{"file":"skeleton.skel"},"premultipliedAlpha":true}"#,
        )
        .expect("outside model.json");
        let manifest = serde_json::json!({
            "models": {
                "char_003_kalts@boc#6": "models/char_003_kalts_boc_6/abc/model.json",
                "char_4087_ines@boc#8": format!("../aurestia-l2d-out-{}/model.json", std::process::id())
            }
        });
        fs::write(root.join("manifest.json"), manifest.to_string()).expect("manifest");

        let index = load_index(&root).expect("index");
        assert_eq!(
            resolve_in(&index, &link("six-star-skins/Kal%27tsit%20-%20Remnant")),
            Some(good.join("skeleton.skel").canonicalize().expect("canon"))
        );
        assert!(resolve_in(&index, &link("six-star-skins/Ines%20-%20Under%20the%20Flaming%20Dome")).is_none());

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    #[ignore = "set AURESTIA_L2D_DIR to verify real local Spine packs"]
    fn local_library_presets_open_and_render() {
        let dir = std::env::var("AURESTIA_L2D_DIR").expect("AURESTIA_L2D_DIR");
        let index = load_index(Path::new(&dir)).expect("load local L2D index");
        let presets = au_home::presets::builtin_presets().expect("presets");
        let mut matched = 0usize;
        for doc in presets {
            let Some(hero) = doc.hero else { continue };
            let Some(skel) = resolve_in(&index, &hero.art) else {
                eprintln!("SKIP  {} (no local L2D match)", doc.name);
                continue;
            };
            let mut runtime = crate::spine::Runtime::open(&skel)
                .unwrap_or_else(|| panic!("failed to open {} ({})", doc.name, skel.display()));
            let frame = runtime
                .frame(720, 0, false, false)
                .unwrap_or_else(|| panic!("failed to render {} ({})", doc.name, skel.display()));
            assert!(
                frame.pixels().any(|p| p[3] > 0),
                "blank frame for {} ({})",
                doc.name,
                skel.display()
            );
            let roles = runtime.rig.roles();
            assert!(roles[0].is_some(), "missing idle role for {}", doc.name);
            eprintln!(
                "OK    {} -> {} ({}x{}, gpu={}, roles={roles:?})",
                doc.name,
                skel.display(),
                frame.width(),
                frame.height(),
                runtime.gpu.is_some()
            );
            matched += 1;
        }
        assert!(matched > 0, "expected at least one matched preset");
    }
}
