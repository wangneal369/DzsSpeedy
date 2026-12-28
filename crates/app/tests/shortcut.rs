use dzs_app::shortcut::{normalize_shortcut, parse_shortcut};

#[test]
fn normalizes_default_shortcuts() {
    assert_eq!(
        normalize_shortcut("Ctrl+Alt+ArrowUp").unwrap(),
        "Ctrl+Alt+ArrowUp"
    );
    assert_eq!(normalize_shortcut("Ctrl+Alt+0").unwrap(), "Ctrl+Alt+0");
    assert_eq!(normalize_shortcut("Shift+1").unwrap(), "Shift+1");
}

#[test]
fn normalizes_modifier_order_case_and_whitespace() {
    assert_eq!(
        normalize_shortcut(" alt + ctrl + shift + f12 ").unwrap(),
        "Ctrl+Shift+Alt+F12"
    );
    assert_eq!(
        normalize_shortcut("CONTROL+ALT+ARROWUP").unwrap(),
        "Ctrl+Alt+ArrowUp"
    );
}

#[test]
fn normalizes_each_modifier() {
    assert_eq!(normalize_shortcut("ctrl+a").unwrap(), "Ctrl+A");
    assert_eq!(normalize_shortcut("shift+a").unwrap(), "Shift+A");
    assert_eq!(normalize_shortcut("alt+a").unwrap(), "Alt+A");
    assert_eq!(
        normalize_shortcut("ctrl+shift+alt+a").unwrap(),
        "Ctrl+Shift+Alt+A"
    );
}

#[test]
fn parses_and_normalizes_punctuation_and_letters() {
    for (input, expected) in [
        ("ctrl+comma", "Ctrl+Comma"),
        ("ctrl+period", "Ctrl+Period"),
        ("ctrl+slash", "Ctrl+Slash"),
        ("ctrl+semicolon", "Ctrl+Semicolon"),
        ("ctrl+quote", "Ctrl+Quote"),
        ("ctrl+bracketleft", "Ctrl+BracketLeft"),
        ("ctrl+bracketright", "Ctrl+BracketRight"),
        ("ctrl+backslash", "Ctrl+Backslash"),
        ("ctrl+minus", "Ctrl+Minus"),
        ("ctrl+equal", "Ctrl+Equal"),
        ("ctrl+backquote", "Ctrl+Backquote"),
        ("ctrl+alt+,", "Ctrl+Alt+Comma"),
        ("ctrl+alt+digit4", "Ctrl+Alt+4"),
        ("alt+keyk", "Alt+K"),
        ("ctrl+f12", "Ctrl+F12"),
        ("shift+space", "Shift+Space"),
    ] {
        assert_eq!(normalize_shortcut(input).unwrap(), expected, "{input}");
    }
    assert_eq!(
        normalize_shortcut("ctrl+shift+period").unwrap(),
        "Ctrl+Shift+Period"
    );
    assert_eq!(
        normalize_shortcut("ctrl+alt+slash").unwrap(),
        "Ctrl+Alt+Slash"
    );
    assert_eq!(normalize_shortcut("alt+keyk").unwrap(), "Alt+K");
}

#[test]
fn empty_shortcut_means_unbound() {
    assert!(parse_shortcut("").unwrap().is_none());
    assert!(parse_shortcut("   ").unwrap().is_none());
    assert_eq!(normalize_shortcut("").unwrap(), "");
}

#[test]
fn rejects_invalid_or_unsupported_shortcuts() {
    for invalid in [
        "Ctrl+",
        "Ctrl+Alt",
        "Ctrl+Alt+NotAKey",
        "Win+A",
        "Meta+A",
        "Ctrl+A+B",
        "ctrl+a+alt",
    ] {
        assert!(
            matches!(parse_shortcut(invalid), Err(_)),
            "expected {invalid:?} to be rejected"
        );
    }
}
