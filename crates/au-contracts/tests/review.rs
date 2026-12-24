#![cfg(test)]
use au_contracts::audio::Span;
use au_contracts::engine::{PlayStatus, PlaybackSlice, SettingKey};
use au_contracts::home::HomeDoc;
use au_contracts::json::read_tolerant;
use serde_json::json;

#[test]
fn keep_a_future_lobby_property_out_of_the_save_path() {
    let mut input = json!({"layouts": {"landscape": {"tiles":[
        {"id":"t", "widget":"clock", "rect":[0,0,10,10], "style":{"futureEffect":true},
         "config":{"a":{"futureEffect":12, "largeNumber":1e100}}}
    ]}}});
    let original = input["layouts"]["landscape"]["tiles"][0]["config"].take();
    input["layouts"]["landscape"]["tiles"][0]["config"] = original.clone();
    let (doc, problems) = read_tolerant::<HomeDoc>(input);
    let doc = doc.unwrap();
    assert_eq!(doc.layouts.landscape.tiles[0].config, original);
    assert_eq!(
        problems.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
        ["layouts.landscape.tiles[0].style.futureEffect"]
    );
}

#[test]
fn errors_refer_to_original_list_positions() {
    let (doc, problems) = read_tolerant::<HomeDoc>(json!({
        "scene":{"effects":[{"effect":"aa"},{"effect":"bb"},{"effect":"rain","amount":false},{"effect":"dust"}]}
    }));
    assert_eq!(doc.unwrap().scene.effects.len(), 2);
    assert_eq!(
        problems.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
        [
            "scene.effects[0].effect",
            "scene.effects[1].effect",
            "scene.effects[2].amount"
        ]
    );
}

#[test]
fn large_geometry_does_not_become_null_on_save() {
    let (doc, problems) = read_tolerant::<HomeDoc>(json!({"scene":{"scale":1e100, "dim":0.5}}));
    let doc = doc.unwrap();
    assert!(doc.scene.scale.is_finite());
    assert_eq!(doc.scene.scale, 1.0);
    assert_eq!(doc.scene.dim, 0.5);
    assert_eq!(problems[0].path, "scene.scale");
}
#[test]
fn only_usable_ui_keys_are_accepted() {
    assert!(SettingKey::Ui(String::new()).check(&json!(null)).is_err());
}
#[test]
fn relay_rejects_credentials_and_missing_hosts() {
    for url in [
        "https://?",
        "https://name:pass@example.invalid",
        "wss://#tag",
        "http://:80",
        "ws://bad:99999",
    ] {
        assert!(SettingKey::ConnectRelay.check(&json!(url)).is_err(), "{url}");
    }
    for url in [
        "",
        "https://example.invalid/connect",
        "ws://127.0.0.1:8000",
        "wss://[::1]:8080/ws",
    ] {
        assert!(SettingKey::ConnectRelay.check(&json!(url)).is_ok(), "{url}");
    }
}
#[test]
fn estimated_position_stays_in_the_loop() {
    let s = PlaybackSlice {
        status: PlayStatus::Playing,
        at_mono_ms: 1000,
        duration_ms: 5000,
        position_ms: 1800,
        loop_range: Some(Span {
            start_ms: 1000,
            end_ms: 2000,
        }),
        ..Default::default()
    };
    assert_eq!(s.position_at(1450), 1250);
    assert_eq!(s.position_at(3450), 1250);
}
#[test]
fn setting_values_are_private_in_diagnostics() {
    use au_contracts::engine::{SettingsIntent, SettingsSlice};
    let value = json!("https://sensitive:hidden@example.invalid/");
    let key = SettingKey::ConnectRelay;
    let set = SettingsIntent::Set {
        key: key.clone(),
        value: value.clone(),
    };
    let slice = SettingsSlice {
        values: std::sync::Arc::new([(key, value)].into()),
        ..Default::default()
    };
    assert!(!format!("{set:?}").contains("sensitive"));
    assert!(!format!("{slice:?}").contains("sensitive"));
}

#[test]
fn an_out_of_range_point_falls_back_alone() {
    let (doc, problems) = read_tolerant::<HomeDoc>(json!({"scene": {"focal": [1e100, 0.2], "dim": 0.3}}));
    let scene = doc.unwrap().scene;
    assert!(scene.focal.x.is_finite());
    assert_eq!(scene.dim, 0.3);
    assert!(problems[0].path.starts_with("scene.focal"));
}

#[test]
fn missing_required_field_is_independent_of_a_bad_neighbour() {
    use au_contracts::home::Skin;

    let mut input = serde_json::to_value(Skin::default()).unwrap();
    input["emblems"] = json!({"clock":{"layers":[{"motion":"wobble"},{"path":"M0 0L1 1"}]}});
    let (doc, problems) = read_tolerant::<Skin>(input);
    assert_eq!(doc.unwrap().emblems["clock"].layers[0].path, "M0 0L1 1");
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert_eq!(problems[0].path, "emblems.clock.layers[0].motion");
    assert_eq!(problems[1].path, "emblems.clock.layers[0]");
    assert!(problems[1].message.contains("path"));
}

#[test]
fn no_marker_always_means_version_one() {
    let old: HomeDoc = serde_json::from_value(json!({})).unwrap();
    assert_eq!(old.schema, 1);
    assert_eq!(HomeDoc::default().schema, HomeDoc::SCHEMA);
    let later = HomeDoc { schema: 2, ..old };
    let written = serde_json::to_value(&later).unwrap();
    assert_eq!(written["schema"], 2);
    let (read, problems) = read_tolerant::<HomeDoc>(written);
    assert!(problems.is_empty());
    assert_eq!(read, Some(later));
}

#[test]
fn an_action_names_what_it_does_not_know_and_keeps_its_arguments() {
    let (doc, problems) = read_tolerant::<HomeDoc>(json!({"layouts": {"landscape": {"tiles": [
        {"id":"t", "widget":"clock", "rect":[0,0,10,10], "actions":{"tap":"queue.clear",
         "hold":{"name":"queue.play", "args":{"futureArgument":7}, "afterwards":"close"}}}
    ]}}}));
    let tile = &doc.unwrap().layouts.landscape.tiles[0];
    let input = serde_json::to_value(tile).unwrap().to_string();
    assert!(
        input.contains("queue.clear") && input.contains("futureArgument"),
        "{input}"
    );
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].path.ends_with("hold.afterwards"), "{problems:?}");
}
