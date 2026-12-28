use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Language {
    ZhCn,
    ZhTw,
    JaJp,
    KoKr,
    DeDe,
    FrFr,
    EnUs,
}

pub const SUPPORTED_LANGUAGES: [Language; 7] = [
    Language::ZhCn,
    Language::ZhTw,
    Language::JaJp,
    Language::KoKr,
    Language::DeDe,
    Language::FrFr,
    Language::EnUs,
];

const ZH_CN_JSON: &str = include_str!("../../../assets/locales/zh-CN.json");
const ZH_TW_JSON: &str = include_str!("../../../assets/locales/zh-TW.json");
const JA_JP_JSON: &str = include_str!("../../../assets/locales/ja-JP.json");
const KO_KR_JSON: &str = include_str!("../../../assets/locales/ko-KR.json");
const DE_DE_JSON: &str = include_str!("../../../assets/locales/de-DE.json");
const FR_FR_JSON: &str = include_str!("../../../assets/locales/fr-FR.json");
const EN_US_JSON: &str = include_str!("../../../assets/locales/en-US.json");

impl Language {
    pub fn parse(code: &str) -> Self {
        match code.trim() {
            "zh-TW" => Self::ZhTw,
            "ja-JP" => Self::JaJp,
            "ko-KR" => Self::KoKr,
            "de-DE" => Self::DeDe,
            "fr-FR" => Self::FrFr,
            "en-US" => Self::EnUs,
            _ => Self::ZhCn,
        }
    }

    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|index| SUPPORTED_LANGUAGES.get(index).copied())
            .unwrap_or(Self::ZhCn)
    }

    pub fn index(self) -> i32 {
        SUPPORTED_LANGUAGES
            .iter()
            .position(|language| *language == self)
            .unwrap_or(0) as i32
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::JaJp => "ja-JP",
            Self::KoKr => "ko-KR",
            Self::DeDe => "de-DE",
            Self::FrFr => "fr-FR",
            Self::EnUs => "en-US",
        }
    }
}

pub fn locale_json(language: Language) -> Option<&'static str> {
    Some(match language {
        Language::ZhCn => ZH_CN_JSON,
        Language::ZhTw => ZH_TW_JSON,
        Language::JaJp => JA_JP_JSON,
        Language::KoKr => KO_KR_JSON,
        Language::DeDe => DE_DE_JSON,
        Language::FrFr => FR_FR_JSON,
        Language::EnUs => EN_US_JSON,
    })
}

pub fn parse_locale(language: Language) -> Result<Value, serde_json::Error> {
    serde_json::from_str(locale_json(language).unwrap_or("{}"))
}

fn catalog() -> &'static BTreeMap<Language, BTreeMap<String, String>> {
    static CATALOG: OnceLock<BTreeMap<Language, BTreeMap<String, String>>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        SUPPORTED_LANGUAGES
            .iter()
            .copied()
            .map(|language| {
                let mut flattened = BTreeMap::new();
                if let Ok(value) = parse_locale(language) {
                    flatten("", &value, &mut flattened);
                }
                (language, flattened)
            })
            .collect()
    })
}

fn flatten(prefix: &str, value: &Value, out: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                let full = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&full, value, out);
            }
        }
        Value::String(text) => {
            out.insert(prefix.to_owned(), text.clone());
        }
        _ => {}
    }
}

pub fn translate(language: Language, key: &str) -> &'static str {
    let catalog = catalog();
    catalog
        .get(&language)
        .and_then(|messages| messages.get(key))
        .or_else(|| {
            catalog
                .get(&Language::EnUs)
                .and_then(|messages| messages.get(key))
        })
        .map(String::as_str)
        .unwrap_or("???")
}

pub fn translate_format(language: Language, key: &str, replacements: &[(&str, &str)]) -> String {
    let mut result = translate(language, key).to_owned();
    for (name, value) in replacements {
        result = result.replace(&format!("{{{{{name}}}}}"), value);
    }
    result
}

pub fn required_keys() -> &'static [&'static str] {
    &[
        "app.title",
        "app.tabs.speed",
        "app.tabs.settings",
        "app.tabs.about",
        "app.direct32",
        "titleBar.cpu",
        "titleBar.ram",
        "tray.show",
        "tray.hide",
        "tray.quit",
        "system.detecting",
        "errors.setSpeed",
        "errors.only32",
        "errors.injectPid",
        "errors.disablePid",
        "errors.openUrl",
        "speed.title",
        "speed.slow",
        "speed.fast",
        "speed.normal",
        "speed.reset",
        "speed.gears",
        "process.title",
        "process.search",
        "process.pid",
        "process.name",
        "process.admin",
        "process.arch",
        "process.memory",
        "process.enable",
        "process.loading",
        "process.noResults",
        "process.asura",
        "process.only32",
        "process.unsupported64",
        "process.statusNotInjected",
        "process.statusInitializing",
        "process.statusEnabled",
        "process.statusDisabled",
        "process.statusFailedRetry",
        "process.lastErrorPrefix",
        "process.detail.title",
        "process.detail.pid",
        "process.detail.name",
        "process.detail.arch",
        "process.detail.windowTitle",
        "process.detail.memory",
        "process.detail.exePath",
        "process.detail.admin",
        "process.detail.standardUser",
        "process.detail.speedStatus",
        "process.detail.injected",
        "process.detail.statusInjected",
        "process.detail.statusEnabled",
        "process.detail.statusDisabled",
        "process.detail.statusInitializing",
        "process.detail.statusFailed",
        "process.detail.statusNotInjected",
        "process.detail.lastError",
        "process.detail.noSelection",
        "process.detail.yes",
        "process.detail.no",
        "process.detail.modules",
        "process.detail.moduleName",
        "process.detail.modulePath",
        "process.detail.moduleBase",
        "process.detail.moduleSize",
        "process.detail.modulesCount",
        "shortcut.notSet",
        "shortcut.press",
        "settings.title",
        "settings.subtitle",
        "settings.speedShortcuts",
        "settings.shortcut",
        "settings.step",
        "settings.increase",
        "settings.decrease",
        "settings.reset",
        "settings.gears",
        "settings.gear",
        "settings.multiplier",
        "settings.general",
        "settings.autoStart",
        "settings.alwaysOnTop",
        "settings.language",
        "settings.capture",
        "settings.clear",
        "settings.registerSuccess",
        "settings.registerFail",
        "settings.registerConflict",
        "settings.registerInvalid",
        "settings.hotkeyUnavailable",
        "settings.autoStartFailed",
        "settings.saveFailed",
        "settings.trayUnavailable",
        "about.title",
        "about.description",
        "about.author",
        "about.license",
        "about.version",
        "about.system",
    ]
}
