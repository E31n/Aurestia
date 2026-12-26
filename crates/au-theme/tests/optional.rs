#![cfg(not(target_family = "wasm"))]

use au_theme::skin::{builtin_skins, bundled_presets, load_theme_directory};
use std::fs;
use std::path::Path;

#[test]
fn only_complete_matching_optional_themes_are_exposed() {
    let root = tempfile::tempdir().unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    for name in ["snowline", "harvest", "velvet"] {
        let target = root.path().join(name);
        fs::create_dir(&target).unwrap();
        for file in fs::read_dir(assets.join("skins").join(name)).unwrap() {
            let file = file.unwrap();
            if file.path().is_file() {
                fs::copy(file.path(), target.join(file.file_name())).unwrap();
            }
        }
    }
    fs::remove_file(root.path().join("harvest/skin.json")).unwrap();
    let font = root.path().join("velvet/display.ttf");
    let mut bytes = fs::read(&font).unwrap();
    bytes[0] ^= 1;
    fs::write(font, bytes).unwrap();
    fs::create_dir(root.path().join("shelf")).unwrap();
    fs::copy(assets.join("presets/shelf.json"), root.path().join("shelf/preset.json")).unwrap();
    load_theme_directory(root.path());
    let ids: Vec<_> = builtin_skins().unwrap().into_iter().map(|s| s.id).collect();
    if option_env!("AURESTIA_THEME_BUNDLE") == Some("signal") {
        assert_eq!(ids, ["aurestia.signal", "aurestia.snowline"]);
        let presets = bundled_presets().unwrap();
        assert_eq!(presets.len(), 3);
        assert!(presets.iter().any(|id| id == "aurestia.shelf"));
    } else {
        assert!(bundled_presets().is_none());
        assert!(ids.iter().any(|id| id == "aurestia.velvet"));
    }
}
