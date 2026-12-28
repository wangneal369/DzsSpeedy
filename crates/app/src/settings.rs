use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::i18n::Language;
use crate::model::clamp_speed;
use crate::shortcut::normalize_shortcut;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsState {
    pub increase_speed_shortcut: String,
    pub increase_speed_step: f64,
    pub decrease_speed_shortcut: String,
    pub decrease_speed_step: f64,
    pub reset_speed_shortcut: String,
    pub gear1_shortcut: String,
    pub gear1_speed: f64,
    pub gear2_shortcut: String,
    pub gear2_speed: f64,
    pub gear3_shortcut: String,
    pub gear3_speed: f64,
    pub gear4_shortcut: String,
    pub gear4_speed: f64,
    pub gear5_shortcut: String,
    pub gear5_speed: f64,
    pub auto_start: bool,
    pub always_on_top: bool,
    pub language: String,
    pub speed: f64,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            increase_speed_shortcut: "Ctrl+Alt+ArrowUp".into(),
            increase_speed_step: 0.5,
            decrease_speed_shortcut: "Ctrl+Alt+ArrowDown".into(),
            decrease_speed_step: 0.5,
            reset_speed_shortcut: "Ctrl+Alt+0".into(),
            gear1_shortcut: "Shift+1".into(),
            gear1_speed: 1.0,
            gear2_shortcut: "Shift+2".into(),
            gear2_speed: 2.0,
            gear3_shortcut: "Shift+3".into(),
            gear3_speed: 5.0,
            gear4_shortcut: String::new(),
            gear4_speed: 10.0,
            gear5_shortcut: String::new(),
            gear5_speed: 100.0,
            auto_start: false,
            always_on_top: false,
            language: Language::ZhCn.code().into(),
            speed: 1.0,
        }
    }
}

impl<'de> Deserialize<'de> for SettingsState {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        let root = value
            .get("settings")
            .filter(|candidate| candidate.is_object())
            .unwrap_or(&value);
        let object = root.as_object().cloned().unwrap_or_default();
        Ok(SettingsState::from_object(&object))
    }
}

impl SettingsState {
    fn from_object(object: &Map<String, Value>) -> Self {
        let defaults = Self::default();
        let mut settings = Self {
            increase_speed_shortcut: read_shortcut(
                object,
                "increaseSpeedShortcut",
                &defaults.increase_speed_shortcut,
            ),
            increase_speed_step: read_step(
                object,
                "increaseSpeedStep",
                defaults.increase_speed_step,
            ),
            decrease_speed_shortcut: read_shortcut(
                object,
                "decreaseSpeedShortcut",
                &defaults.decrease_speed_shortcut,
            ),
            decrease_speed_step: read_step(
                object,
                "decreaseSpeedStep",
                defaults.decrease_speed_step,
            ),
            reset_speed_shortcut: read_shortcut(
                object,
                "resetSpeedShortcut",
                &defaults.reset_speed_shortcut,
            ),
            gear1_shortcut: read_shortcut(object, "gear1Shortcut", &defaults.gear1_shortcut),
            gear1_speed: read_speed(object, "gear1Speed", defaults.gear1_speed),
            gear2_shortcut: read_shortcut(object, "gear2Shortcut", &defaults.gear2_shortcut),
            gear2_speed: read_speed(object, "gear2Speed", defaults.gear2_speed),
            gear3_shortcut: read_shortcut(object, "gear3Shortcut", &defaults.gear3_shortcut),
            gear3_speed: read_speed(object, "gear3Speed", defaults.gear3_speed),
            gear4_shortcut: read_shortcut(object, "gear4Shortcut", &defaults.gear4_shortcut),
            gear4_speed: read_speed(object, "gear4Speed", defaults.gear4_speed),
            gear5_shortcut: read_shortcut(object, "gear5Shortcut", &defaults.gear5_shortcut),
            gear5_speed: read_speed(object, "gear5Speed", defaults.gear5_speed),
            auto_start: read_bool(object, "autoStart", defaults.auto_start),
            always_on_top: read_bool(object, "alwaysOnTop", defaults.always_on_top),
            language: read_language(object, "language", &defaults.language),
            speed: read_speed(object, "speed", defaults.speed),
        };
        settings.speed = clamp_speed(settings.speed);
        settings
    }
}

fn read_bool(object: &Map<String, Value>, key: &str, fallback: bool) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(fallback)
}

fn read_shortcut(object: &Map<String, Value>, key: &str, fallback: &str) -> String {
    match object.get(key).and_then(Value::as_str) {
        Some(value) => normalize_shortcut(value).unwrap_or_else(|_| fallback.to_owned()),
        None => fallback.to_owned(),
    }
}

fn read_language(object: &Map<String, Value>, key: &str, fallback: &str) -> String {
    let requested = object.get(key).and_then(Value::as_str).unwrap_or(fallback);
    Language::parse(requested).code().into()
}

fn read_step(object: &Map<String, Value>, key: &str, fallback: f64) -> f64 {
    object
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value > 0.0 && *value <= 1000.0)
        .unwrap_or(fallback)
}

fn read_speed(object: &Map<String, Value>, key: &str, fallback: f64) -> f64 {
    object
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(clamp_speed)
        .unwrap_or(fallback)
}

pub fn default_settings_path() -> PathBuf {
    env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("DzsSpeedy")
        .join("settings.json")
}

pub fn load_settings(path: &Path) -> SettingsState {
    load_settings_report(path).0
}

pub fn load_settings_report(path: &Path) -> (SettingsState, Option<String>) {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (SettingsState::default(), None),
        Err(error) => {
            return (
                SettingsState::default(),
                Some(format!("settings read failed ({}): {error}", path.display())),
            );
        }
    };
    match serde_json::from_str::<SettingsState>(&contents) {
        Ok(settings) => (settings, None),
        Err(error) => {
            let backup_path = path.with_file_name(format!(
                "{}.corrupt",
                path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default()
            ));
            let backup = fs::rename(path, &backup_path);
            let message = match backup {
                Ok(()) => format!(
                    "settings.json is corrupt and was backed up to {}: {error}",
                    backup_path.display()
                ),
                Err(backup_error) => {
                    format!("settings.json is corrupt ({error}); backup failed: {backup_error}")
                }
            };
            (SettingsState::default(), Some(message))
        }
    }
}

pub fn save_settings(path: &Path, settings: &SettingsState) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "settings path has no parent")
    })?;
    fs::create_dir_all(parent)?;

    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(".settings-{}-{counter}.tmp", std::process::id()));
    let bytes = serde_json::to_vec_pretty(settings)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

    let write_result = (|| {
        let mut file = File::create(&temp_path)?;
        file.write_all(&bytes)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    let replace_result = replace_file(&temp_path, path);
    if replace_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    replace_result
}

#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let source = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let destination = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(destination.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|error| io::Error::from_raw_os_error(error.code().0))
}

#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}
