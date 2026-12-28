use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use dzs_app::settings::{load_settings, load_settings_report, save_settings, SettingsState};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_settings_path(name: &str) -> PathBuf {
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dzs-app-{name}-{}-{unique}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir.join("settings.json")
}

#[test]
fn defaults_match_legacy_settings() {
    let settings = SettingsState::default();
    assert_eq!(settings.increase_speed_shortcut, "Ctrl+Alt+ArrowUp");
    assert_eq!(settings.increase_speed_step, 0.5);
    assert_eq!(settings.decrease_speed_shortcut, "Ctrl+Alt+ArrowDown");
    assert_eq!(settings.decrease_speed_step, 0.5);
    assert_eq!(settings.reset_speed_shortcut, "Ctrl+Alt+0");
    assert_eq!(settings.gear1_shortcut, "Shift+1");
    assert_eq!(settings.gear1_speed, 1.0);
    assert_eq!(settings.gear2_shortcut, "Shift+2");
    assert_eq!(settings.gear2_speed, 2.0);
    assert_eq!(settings.gear3_shortcut, "Shift+3");
    assert_eq!(settings.gear3_speed, 5.0);
    assert_eq!(settings.gear4_shortcut, "");
    assert_eq!(settings.gear4_speed, 10.0);
    assert_eq!(settings.gear5_shortcut, "");
    assert_eq!(settings.gear5_speed, 100.0);
    assert!(!settings.auto_start);
    assert!(!settings.always_on_top);
    assert_eq!(settings.language, "zh-CN");
    assert_eq!(settings.speed, 1.0);
}

#[test]
fn serializes_with_legacy_camel_case_keys() {
    let value = serde_json::to_value(SettingsState::default()).unwrap();
    for key in [
        "increaseSpeedShortcut",
        "increaseSpeedStep",
        "decreaseSpeedShortcut",
        "decreaseSpeedStep",
        "resetSpeedShortcut",
        "gear1Shortcut",
        "gear1Speed",
        "gear2Shortcut",
        "gear2Speed",
        "gear3Shortcut",
        "gear3Speed",
        "gear4Shortcut",
        "gear4Speed",
        "gear5Shortcut",
        "gear5Speed",
        "autoStart",
        "alwaysOnTop",
        "language",
        "speed",
    ] {
        assert!(value.get(key).is_some(), "missing serialized field {key}");
    }
}

#[test]
fn partial_and_corrupt_json_backfills_defaults() {
    let path = temp_settings_path("backfill");
    fs::write(
        &path,
        r#"{
            "increaseSpeedShortcut": 42,
            "increaseSpeedStep": 0.25,
            "gear2Speed": 3.5,
            "alwaysOnTop": true,
            "language": "ja-JP",
            "speed": "not-a-number"
        }"#,
    )
    .unwrap();

    let settings = load_settings(&path);
    assert_eq!(settings.increase_speed_shortcut, "Ctrl+Alt+ArrowUp");
    assert_eq!(settings.increase_speed_step, 0.25);
    assert_eq!(settings.decrease_speed_shortcut, "Ctrl+Alt+ArrowDown");
    assert_eq!(settings.gear2_speed, 3.5);
    assert!(settings.always_on_top);
    assert_eq!(settings.language, "ja-JP");
    assert_eq!(settings.speed, 1.0);

    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn supports_legacy_settings_wrapper_and_corrupt_files() {
    let path = temp_settings_path("wrapper");
    fs::write(
        &path,
        r#"{"settings":{"increaseSpeedShortcut":"Ctrl+Alt+K","gear5Speed":250.0}}"#,
    )
    .unwrap();
    let wrapped = load_settings(&path);
    assert_eq!(wrapped.increase_speed_shortcut, "Ctrl+Alt+K");
    assert_eq!(wrapped.gear5_speed, 250.0);

    fs::write(
        &path,
        r#"{"increaseSpeedShortcut":"Win+A","decreaseSpeedStep":-1,"speed":2000}"#,
    )
    .unwrap();
    let repaired = load_settings(&path);
    assert_eq!(repaired.increase_speed_shortcut, "Ctrl+Alt+ArrowUp");
    assert_eq!(repaired.decrease_speed_step, 0.5);
    assert_eq!(repaired.speed, 1000.0);

    fs::write(&path, "{ definitely not json").unwrap();
    let (recovered, warning) = load_settings_report(&path);
    assert_eq!(recovered, SettingsState::default());
    assert!(warning.is_some(), "corrupt JSON must surface a warning");
    assert!(!path.exists(), "corrupt settings.json must be moved aside");
    let backup = path.with_file_name("settings.json.corrupt");
    assert!(backup.is_file(), "corrupt settings.json backup was not created");
    assert_eq!(
        load_settings(&path.with_file_name("missing.json")),
        SettingsState::default()
    );
    let (_, missing_warning) = load_settings_report(&path.with_file_name("missing.json"));
    assert_eq!(missing_warning, None, "missing file must load defaults without error");

    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn atomic_save_and_load_round_trip_leaves_no_temporary_file() {
    let path = temp_settings_path("round-trip");
    let mut expected = SettingsState::default();
    expected.increase_speed_step = 0.75;
    expected.gear4_shortcut = "Ctrl+Alt+4".into();
    expected.gear4_speed = 12.5;
    expected.always_on_top = true;
    expected.language = "de-DE".into();
    expected.speed = 2.25;

    save_settings(&path, &expected).unwrap();
    assert_eq!(load_settings(&path), expected);

    expected.speed = 5.5;
    expected.gear5_shortcut = "Ctrl+Alt+5".into();
    save_settings(&path, &expected).unwrap();
    assert_eq!(load_settings(&path), expected);

    let entries = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert_eq!(entries, vec!["settings.json"]);

    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
