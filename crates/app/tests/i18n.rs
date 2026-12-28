use std::collections::{BTreeMap, BTreeSet};

use dzs_app::i18n::{
    locale_json, parse_locale, required_keys, translate, Language, SUPPORTED_LANGUAGES,
};
use serde_json::Value;

fn flatten(prefix: &str, value: &Value, out: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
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
        other => panic!("locale value for {prefix} must be a string, got {other:?}"),
    }
}

#[test]
fn all_seven_locales_have_strict_key_parity_and_no_empty_values() {
    assert_eq!(SUPPORTED_LANGUAGES.len(), 7);
    let mut expected_keys: Option<BTreeSet<String>> = None;

    for language in SUPPORTED_LANGUAGES {
        let root: Value = parse_locale(language)
            .unwrap_or_else(|error| panic!("failed to parse {} locale: {error}", language.code()));
        let mut flat = BTreeMap::new();
        flatten("", &root, &mut flat);
        assert!(
            flat.values().all(|value| !value.trim().is_empty()),
            "{} contains an empty translation",
            language.code()
        );

        let keys = flat.keys().cloned().collect::<BTreeSet<_>>();
        if let Some(expected) = &expected_keys {
            let missing = expected.difference(&keys).collect::<Vec<_>>();
            let extra = keys.difference(expected).collect::<Vec<_>>();
            assert!(
                missing.is_empty() && extra.is_empty(),
                "{} key mismatch: missing={missing:?}, extra={extra:?}",
                language.code()
            );
        } else {
            expected_keys = Some(keys);
        }
    }
}

#[test]
fn every_app_used_key_resolves_in_every_locale() {
    let keys = required_keys();
    assert!(!keys.is_empty());
    for language in SUPPORTED_LANGUAGES {
        let json = locale_json(language).unwrap();
        assert!(!json.trim().is_empty());
        let mut flat = BTreeMap::new();
        let root: Value = serde_json::from_str(json).unwrap();
        flatten("", &root, &mut flat);
        for key in keys {
            assert!(flat.contains_key(*key), "key {key} missing in parsed {} JSON", language.code());
            let value = translate(language, key);
            assert_ne!(value, "???", "translate({key}) returned ??? for {}", language.code());
            assert_eq!(Some(value), flat.get(*key).map(String::as_str), "mismatch for {key} in {}", language.code());
        }
    }
}

#[test]
fn unknown_key_returns_question_mark_placeholder() {
    for language in SUPPORTED_LANGUAGES {
        assert_eq!(translate(language, "totally.unknown.missing.key"), "???");
    }
}

#[test]
fn runtime_uses_only_declared_locale_keys() {
    let source = include_str!("../src/runtime.rs");
    let prefixes = [
        "app.",
        "titleBar.",
        "tray.",
        "system.",
        "errors.",
        "speed.",
        "process.",
        "shortcut.",
        "settings.",
        "about.",
    ];
    let declared = required_keys().iter().copied().collect::<BTreeSet<_>>();
    let mut used = BTreeSet::new();

    for prefix in prefixes {
        let needle = format!("\"{prefix}");
        for (position, _) in source.match_indices(&needle) {
            let rest = &source[position + 1..];
            let end = rest
                .find('"')
                .unwrap_or_else(|| panic!("unterminated locale key after {needle}"));
            used.insert(rest[..end].to_owned());
        }
    }

    for key in &used {
        assert!(
            declared.contains(key.as_str()),
            "{key} is used by runtime.rs but missing from required_keys()"
        );
        for language in SUPPORTED_LANGUAGES {
            assert_ne!(
                translate(language, key),
                "???",
                "{key} is missing from {}",
                language.code()
            );
        }
    }
}

#[test]
fn unknown_language_and_key_fall_back_without_panicking() {
    assert_eq!(Language::parse("xx-YY"), Language::ZhCn);
    assert_eq!(translate(Language::EnUs, "does.not.exist"), "???");
}
