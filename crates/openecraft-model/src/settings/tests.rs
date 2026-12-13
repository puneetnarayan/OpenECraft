use super::*;

fn values(pairs: &[(&str, &str)]) -> Values {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn levels(company: &str, workstation: &str, user: &str) -> Levels {
    let at = |v: &str| if v.is_empty() { Values::new() } else { values(&[(WARN_MOVED, v)]) };
    Levels { company: at(company), workstation: at(workstation), user: at(user) }
}

#[test]
fn a_setting_resolves_project_then_user_then_workstation_then_company_then_default() {
    let mut prj = Project::default();
    assert_eq!(resolve(&prj, WARN_MOVED), (String::new(), SettingLevel::Default));
    with_levels(levels("true", "", ""), || assert_eq!(resolve(&prj, WARN_MOVED), ("true".into(), SettingLevel::Company)));
    with_levels(levels("true", "false", ""), || assert_eq!(resolve(&prj, WARN_MOVED), ("false".into(), SettingLevel::Workstation)));
    with_levels(levels("true", "false", "true"), || assert_eq!(resolve(&prj, WARN_MOVED), ("true".into(), SettingLevel::User)));
    set(&mut prj, "warn_moved", "no").unwrap();
    with_levels(levels("true", "true", "true"), || {
        assert_eq!(resolve(&prj, WARN_MOVED), ("false".into(), SettingLevel::Project));
        assert!(!get_bool(&prj, WARN_MOVED));
    });
}

#[test]
fn origin_names_the_level_a_setting_comes_from() {
    let prj = Project::default();
    let origin = || properties::origin(&prj, &Object::Project, WARN_MOVED);
    with_levels(levels("true", "", ""), || assert_eq!(origin(), Origin::Company));
    with_levels(levels("", "true", ""), || assert_eq!(origin(), Origin::Workstation));
    with_levels(levels("", "", "true"), || assert_eq!(origin(), Origin::User));
    assert_eq!(origin(), Origin::None);
    // Another thread sees the installed levels, not those of with_levels.
    with_levels(levels("", "", "true"), || assert_eq!(std::thread::spawn(|| outer(WARN_MOVED)).join().unwrap(), None));
}

#[test]
fn reset_falls_back_to_the_level_above() {
    let mut prj = Project::default();
    with_levels(levels("", "", "true"), || {
        set(&mut prj, WARN_MOVED, "false").unwrap();
        assert_eq!(resolve(&prj, WARN_MOVED).1, SettingLevel::Project);
        reset(&mut prj, WARN_MOVED).unwrap();
        assert_eq!(resolve(&prj, WARN_MOVED), ("true".into(), SettingLevel::User));
        let at = at_levels(&prj, WARN_MOVED);
        assert_eq!(at.iter().find(|(l, _)| *l == SettingLevel::User).map(|(_, v)| v.as_str()), Some("true"));
        assert_eq!(at.iter().find(|(l, _)| *l == SettingLevel::Project).map(|(_, v)| v.as_str()), Some(""));
    });
    assert!(set(&mut prj, "no_such_setting", "1").is_err());
    assert!(set(&mut prj, WARN_MOVED, "maybe").is_err());
}

#[test]
fn the_legacy_warn_moved_field_is_read_and_cleared_on_set() {
    let mut prj = Project::default();
    prj.wire_settings.warn_moved = true;
    with_levels(levels("", "", "false"), || assert_eq!(resolve(&prj, WARN_MOVED), ("true".into(), SettingLevel::Project)));
    assert_eq!(project_values(&prj), values(&[(WARN_MOVED, "true")]));
    set(&mut prj, WARN_MOVED, "false").unwrap();
    assert!(!prj.wire_settings.warn_moved);
    assert_eq!(resolve(&prj, WARN_MOVED), ("false".into(), SettingLevel::Project));
    // A write through the property clears it too, so a reset does not bring the old value back.
    prj.wire_settings.warn_moved = true;
    properties::set(&mut prj, &Object::Project, WARN_MOVED, "").unwrap();
    assert!(!prj.wire_settings.warn_moved);
    assert_eq!(resolve(&prj, WARN_MOVED), (String::new(), SettingLevel::Default));
}

#[test]
fn levels_round_trip_through_json_and_ignore_unknown_keys() {
    let (read, notes) = parse(r#"{ "project.warn_moved": true, "setting.unknown": "x" }"#).unwrap();
    assert_eq!(read, values(&[(WARN_MOVED, "true")]));
    assert_eq!(notes.len(), 1);
    assert_eq!(parse(r#"{ "warn_moved": "maybe" }"#).unwrap().1.len(), 1);
    assert!(parse("[1]").is_err());
    let mut v = Values::new();
    assert_eq!(set_in(&mut v, "warn_moved", "yes"), Ok(WARN_MOVED));
    assert_eq!(v, values(&[(WARN_MOVED, "true")]));
    set_in(&mut v, WARN_MOVED, "").unwrap();
    assert!(v.is_empty());
    assert_eq!(SettingLevel::parse("workstation"), Ok(SettingLevel::Workstation));
    assert!(SettingLevel::parse("page").is_err());
}

#[test]
fn a_project_without_its_own_value_follows_the_user_level() {
    let prj = Project::default();
    with_levels(levels("", "", "true"), || {
        assert!(get_bool(&prj, WARN_MOVED));
        assert_eq!(properties::get(&prj, &Object::Project, WARN_MOVED), "true");
    });
    assert!(!get_bool(&prj, WARN_MOVED));
}

#[test]
fn the_project_file_holds_only_the_project_level() {
    let mut prj = Project::default();
    with_levels(levels("true", "true", "true"), || {
        let json = serde_json::to_string(&prj).unwrap();
        assert!(!json.contains(WARN_MOVED), "outer levels are not saved");
        set(&mut prj, WARN_MOVED, "true").unwrap();
    });
    assert_eq!(prj.info.properties.get(WARN_MOVED).map(String::as_str), Some("true"));
    let json = serde_json::to_string(&prj).unwrap();
    assert!(json.contains(WARN_MOVED) && !json.contains("\"warn_moved\""));
}

#[test]
fn a_level_file_with_a_byte_order_mark_is_read() {
    let (read, notes) = parse("\u{feff}{ \"project.warn_moved\": \"true\" }").unwrap();
    assert_eq!((read, notes), (values(&[(WARN_MOVED, "true")]), Vec::new()));
}

#[test]
fn the_full_key_wins_over_the_short_name_with_a_note() {
    // The short name sorts after the full key, so the order of the file must not decide.
    let (read, notes) = parse(r#"{ "warn_moved": true, "project.warn_moved": "false" }"#).unwrap();
    assert_eq!(read, values(&[(WARN_MOVED, "false")]));
    assert_eq!(notes.len(), 1);
}

#[test]
fn the_start_settings_are_read_from_a_level_file() {
    let (read, notes) = parse(r#"{ "reopen_last_project": true, "project.reopen_last_page": "yes" }"#).unwrap();
    assert_eq!(read, values(&[(REOPEN_PAGE, "true"), (REOPEN_PROJECT, "true")]));
    assert!(notes.is_empty(), "{notes:?}");
    let user = Levels { user: read, ..Default::default() };
    with_levels(user, || {
        assert_eq!(outer(REOPEN_PROJECT), Some(("true".to_string(), SettingLevel::User)));
        assert_eq!(outer(REOPEN_PAGE).map(|v| v.1), Some(SettingLevel::User));
    });
    assert_eq!(parse(r#"{ "reopen_last_page": "maybe" }"#).unwrap().1.len(), 1);
}

#[test]
fn the_start_settings_are_refused_at_the_project_level() {
    let mut prj = Project::default();
    for key in [REOPEN_PROJECT, "reopen_last_page"] {
        let e = set(&mut prj, key, "true").unwrap_err();
        assert!(e.contains("set_setting_level") && e.contains("On startup"), "{e}");
    }
    // The Properties pane, key pickers and placeholders do not offer them for the project.
    let keys = crate::properties::keys_of(&prj, &Object::Project, false, false);
    assert!(!keys.iter().any(|(k, _)| machine_only(k)), "machine-only keys listed");
    assert!(keys.iter().any(|(k, _)| k == WARN_MOVED), "the other settings stay");
    // Removing is no value either way; the project lists none of them.
    assert!(reset(&mut prj, REOPEN_PROJECT).is_ok());
    assert!(!project_values(&prj).contains_key(REOPEN_PROJECT));
    // Only the levels of this computer give them a value.
    let user = Levels { user: values(&[(REOPEN_PROJECT, "true")]), ..Default::default() };
    with_levels(user, || {
        assert_eq!(resolve(&prj, REOPEN_PROJECT), ("true".to_string(), SettingLevel::User));
        assert!(machine_only(REOPEN_PAGE) && machine_only(REOPEN_DIALOGS) && !machine_only(WARN_MOVED));
    });
}
