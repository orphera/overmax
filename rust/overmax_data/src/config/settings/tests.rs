use super::{
    diff_settings, load_base_settings_from_paths, load_merged_settings_from_paths,
    merge_settings_layers, normalize_settings, save_user_settings_to_path, AutoUploadScope,
    Settings, SettingsPaths,
};
use serde_json::{json, Value};
use std::fs;

#[test]
fn load_base_ignores_user_json_layer() {
    let root = std::env::temp_dir().join(format!("overmax-base-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("settings.json"), r#"{"overlay":{"scale":1.25}}"#).unwrap();
    fs::write(
        root.join("settings.user.json"),
        r#"{"overlay":{"base_opacity":0.3}}"#,
    )
    .unwrap();

    let defaults = json!({"overlay":{"scale":1.0,"base_opacity":0.8}});
    let paths = SettingsPaths::in_dir(&root);
    let base = load_base_settings_from_paths(&paths, defaults.clone());
    assert_eq!(base["overlay"]["scale"], json!(1.25));
    assert_eq!(base["overlay"]["base_opacity"], json!(0.8));

    let merged = load_merged_settings_from_paths(&paths, defaults);
    assert_eq!(merged["overlay"]["base_opacity"], json!(0.3));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn user_settings_override_packaged_settings_and_defaults() {
    let merged = merge_settings_layers(
        json!({
            "overlay": {"scale": 1.0, "base_opacity": 0.8},
            "varchive": {"cache_ttl_sec": 86400}
        }),
        json!({
            "overlay": {"base_opacity": 0.6},
            "varchive": {"cache_ttl_sec": 60}
        }),
        json!({
            "overlay": {"scale": 1.25}
        }),
    );

    assert_eq!(merged["overlay"]["scale"], json!(1.25));
    assert_eq!(merged["overlay"]["base_opacity"], json!(0.6));
    assert_eq!(merged["varchive"]["cache_ttl_sec"], json!(60));
}

#[test]
fn non_object_layers_are_ignored() {
    let merged = merge_settings_layers(
        json!({"overlay": {"scale": 1.0}}),
        Value::Null,
        json!(["invalid"]),
    );

    assert_eq!(merged, json!({"overlay": {"scale": 1.0}}));
}

#[test]
fn loads_settings_json_then_user_settings_json_from_root() {
    let root = std::env::temp_dir().join(format!("overmax-settings-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    fs::write(root.join("settings.json"), r#"{"overlay":{"scale":1.25}}"#).unwrap();
    fs::write(
        root.join("settings.user.json"),
        r#"{"overlay":{"base_opacity":0.7}}"#,
    )
    .unwrap();

    let paths = SettingsPaths::in_dir(&root);
    let merged = load_merged_settings_from_paths(&paths, json!({"overlay":{"scale":1.0}}));
    assert_eq!(merged["overlay"]["scale"], json!(1.25));
    assert_eq!(merged["overlay"]["base_opacity"], json!(0.7));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn uses_python_compatible_file_names() {
    let paths = SettingsPaths::in_dir("data");

    assert!(paths.settings_json.ends_with("settings.json"));
    assert!(paths.settings_user_json.ends_with("settings.user.json"));
}

#[test]
fn test_diff_settings() {
    let base = json!({
        "a": 1,
        "b": {"x": 10, "y": 20},
        "c": 3
    });
    let current = json!({
        "a": 1,
        "b": {"x": 10, "y": 25, "z": 30},
        "d": 4
    });

    let diff = diff_settings(&base, &current);
    assert_eq!(
        diff,
        json!({
            "b": {"y": 25, "z": 30},
            "d": 4
        })
    );
}

#[test]
fn test_normalize_settings() {
    let mut settings = json!({
        "language": "fr", // unknown should reset to "auto"
        "overlay": {
            "scale": 1.1, // should snap to 1.0 or 1.25. (1.1-1.0)=0.1, (1.25-1.1)=0.15 => 1.0
            "base_opacity": 1.5 // should clamp to 1.0
        },
        "varchive": {
            "auto_upload": {"delay_sec": 10} // should snap to 3
        },
        "recommend": {
            "target_rate": 99.6 // should snap to 99.5 or 99.7 => (99.6-99.5)=0.1 vs (99.7-99.6)=0.1 => 99.5
        },
        "ipc": {
            "port": 99999 // out of 1024..=65535, should fall back to 30110
        }
    });

    normalize_settings(&mut settings);

    assert_eq!(settings["language"], json!("auto"));
    assert_eq!(settings["overlay"]["scale"], json!(1.0));
    assert_eq!(settings["overlay"]["base_opacity"], json!(1.0));
    assert_eq!(settings["varchive"]["auto_upload"]["delay_sec"], json!(3));
    assert_eq!(settings["recommend"]["target_rate"], json!(99.5));
    assert_eq!(settings["ipc"]["port"], json!(30110));
}

#[test]
fn capture_intervals_stay_in_range() {
    for (active, background, idle, expected) in [
        (json!(0), json!(0), json!(0), (16, 100, 0.5)),
        (json!(-5), json!(1e300), json!(1e300), (16, 5000, 10.0)),
        (json!(33.5), json!(250), json!(2), (33, 250, 2.0)),
        (json!(120), json!(500), json!(0.5), (120, 500, 0.5)),
    ] {
        let mut settings = json!({"screen_capture": {
            "active_sleep_ms": active,
            "background_sleep_ms": background,
            "idle_sleep_sec": idle,
        }});
        normalize_settings(&mut settings);
        let read = serde_json::from_value::<Settings>(settings).unwrap();
        let capture = read.screen_capture;
        assert_eq!(
            (
                capture.active_sleep_ms,
                capture.background_sleep_ms,
                capture.idle_sleep_sec
            ),
            expected
        );
    }
}

#[test]
fn auto_upload_defaults_off_result_only_three_seconds() {
    let settings: Settings = serde_json::from_value(json!({"varchive": {}})).unwrap();
    let auto = settings.varchive.auto_upload;
    assert!(!auto.enabled);
    assert_eq!(auto.scope, AutoUploadScope::ResultOnly);
    assert_eq!(auto.delay_sec, 3);
}

/// 저장소의 `settings.json`에 사용자 값을 얹어 `Settings`로 읽는다.
fn settings_with(user: Value) -> Settings {
    let packaged = include_str!("../../../../../settings.json");
    let defaults = serde_json::from_str(packaged).unwrap();
    serde_json::from_value(merge_settings_layers(defaults, json!({}), user)).unwrap()
}

#[test]
fn a_wrong_value_does_not_take_the_others_with_it() {
    let good = || {
        json!({
            "recommend": {"target_rate": 97.0},
            "sync_filter": {"mode_4b": false},
            "varchive": {"user_map": {"1": {"v_id": "me"}}},
        })
    };
    for wrong in [
        json!({"overlay": {"lite_mode": "yes"}}),
        json!({"overlay": {"always_visible": 1}}),
        json!({"overlay": {"position": {"x": "5"}}}),
        json!({"overlay": {"scale": {"x": 1}}}),
        json!({"overlay": 5}),
        json!({"varchive": {"auto_upload": {"scope": "everywhere", "enabled": "yes"}}}),
        json!({"varchive": {"user_map": {"2": 5}}}),
        json!({"ipc": {"port": 99999}}),
    ] {
        let mut user = good();
        super::merge_layer(&mut user, wrong.clone(), "", &|_| true);
        assert_eq!(settings_with(user), settings_with(good()), "{wrong}");
    }
}

#[test]
fn a_wrong_value_in_an_account_keeps_the_account() {
    let user = json!({"varchive": {"user_map": {"1": {"v_id": "me", "account_path": 5}}}});
    let accounts = settings_with(user).varchive.user_map;
    assert_eq!(accounts["1"].v_id.as_deref(), Some("me"));
    assert_eq!(accounts["1"].account_path, None);
}

#[test]
fn old_accounts_are_read() {
    let user = json!({"varchive": {"user_map": {"1": "me"}}});
    let accounts = settings_with(user).varchive.user_map;
    assert_eq!(accounts["1"].v_id.as_deref(), Some("me"));
    assert_eq!(accounts["1"].account_path.as_deref(), Some(""));
}

#[test]
fn normalize_settings_keeps_valid_auto_upload_values() {
    let original = json!({
        "varchive": {
            "auto_upload": {"enabled": true, "scope": "select_and_result", "delay_sec": 0}
        }
    });
    let mut settings = original.clone();

    normalize_settings(&mut settings);

    assert_eq!(settings, original);
}

#[test]
fn test_normalize_settings_keeps_valid_language() {
    for valid in ["ko", "en", "ja", "auto"] {
        let mut settings = json!({"language": valid});
        normalize_settings(&mut settings);
        assert_eq!(settings["language"], json!(valid));
    }
}

#[test]
fn user_settings_with_a_bom_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let paths = SettingsPaths::in_dir(dir.path());
    fs::write(
        &paths.settings_user_json,
        "\u{feff}{\"overlay\":{\"scale\":1.25}}",
    )
    .unwrap();

    let merged = load_merged_settings_from_paths(&paths, json!({"overlay":{"scale":1.0}}));

    assert_eq!(merged["overlay"]["scale"], json!(1.25));
    assert!(paths.settings_user_json.exists());
}

#[test]
fn unreadable_user_settings_are_set_aside() {
    for text in [
        r#"{"varchive":{"user_map":{"1":{"v_id":"me"}},}}"#,
        "[]",
        "",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let paths = SettingsPaths::in_dir(dir.path());
        fs::write(&paths.settings_user_json, text).unwrap();
        let defaults = json!({"overlay":{"scale":1.0}});

        assert_eq!(
            load_merged_settings_from_paths(&paths, defaults.clone()),
            defaults
        );
        save_user_settings_to_path(
            &paths.settings_user_json,
            &json!({"overlay":{"scale":1.25}}),
        )
        .unwrap();

        let kept = fs::read_to_string(dir.path().join("settings.user.json.bad")).unwrap();
        assert_eq!(kept, text);
    }
}

/// 기본값은 `settings.json`과 `Default` 두 곳에 있다. 둘이 어긋나면 여기서 걸린다.
#[test]
fn packaged_settings_match_the_defaults() {
    assert_eq!(settings_with(json!({})), Settings::default());
}
