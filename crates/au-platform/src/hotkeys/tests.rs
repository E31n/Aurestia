use super::*;

#[test]
fn replacing_shortcuts_reuses_native_keys_and_retires_old_actions() {
    let open = Action::new("app.open");
    let first = "Ctrl+Alt+A".parse::<HotKey>().unwrap();
    let removed = "Ctrl+Alt+M".parse::<HotKey>().unwrap();
    let mut keys = Shortcuts::default();
    assert!(
        keys.bind(
            [
                ("Ctrl+Alt+A".into(), open.clone()),
                ("Ctrl+Alt+M".into(), command("mini-player"))
            ],
            |_| true
        )
        .is_empty()
    );
    let mut registered = Vec::new();
    let mut released = Vec::new();
    let errors = keys.replace(
        BTreeMap::from([
            ("Alt+Control+A".into(), command("next")),
            ("Ctrl+Alt+B".into(), open.clone()),
            ("Ctrl+Alt+C".into(), command("previous")),
        ]),
        |key| {
            registered.push(key);
            registered.len() == 1
        },
        |key| released.push(key),
    );
    assert_eq!(registered.len(), 2);
    assert_eq!(released, [removed]);
    assert_eq!(keys.action(first.id()), Some(&command("next")));
    assert_eq!(keys.action(removed.id()), None);
    assert_eq!(keys.action(registered[0].id()), Some(&open));
    assert_eq!(keys.action(registered[1].id()), None);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, ErrorCode::Conflict);
    assert_eq!(errors[0].message, "Ctrl+Alt+C");

    assert!(
        keys.replace(BTreeMap::new(), |_| panic!(), |key| released.push(key))
            .is_empty()
    );
    assert_eq!(released.len(), 3);
    assert!(keys.0.is_empty());
}

#[test]
fn editor_uses_native_aliases_and_rejects_bad_chords() {
    let keys = defaults();
    assert_eq!(
        validate("alt+control+keya", &keys).unwrap_err().code,
        ErrorCode::Conflict
    );
    assert_eq!(validate("Ctrl++", &keys).unwrap_err().code, ErrorCode::InvalidInput);
    assert!(validate("Ctrl+Shift+F9", &keys).is_ok());
}

#[test]
fn an_empty_saved_map_disables_every_default() {
    let mut settings = SettingsSlice::default();
    assert_eq!(from_settings(&settings), defaults());
    Arc::make_mut(&mut settings.values).insert(
        au_contracts::engine::SettingKey::Ui("desktop.shortcuts".into()),
        serde_json::json!({}),
    );
    assert!(from_settings(&settings).is_empty());
}
