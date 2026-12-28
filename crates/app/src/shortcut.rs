use std::fmt;
use std::str::FromStr;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedShortcut {
    pub modifiers: Modifiers,
    pub key: Code,
    pub normalized: String,
}

impl ParsedShortcut {
    pub fn hotkey(&self) -> HotKey {
        HotKey::new(Some(self.modifiers), self.key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutError {
    message: String,
}

impl ShortcutError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ShortcutError {}

pub fn normalize_shortcut(input: &str) -> Result<String, ShortcutError> {
    Ok(parse_shortcut(input)?
        .map(|parsed| parsed.normalized)
        .unwrap_or_default())
}

pub fn parse_shortcut(input: &str) -> Result<Option<ParsedShortcut>, ShortcutError> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }

    let mut modifiers = Modifiers::empty();
    let mut key = None;
    for raw_token in input.split('+') {
        let token = raw_token.trim();
        if token.is_empty() {
            return Err(ShortcutError::new(format!(
                "empty token in shortcut {input:?}"
            )));
        }
        if let Some(modifier) = parse_modifier(token)? {
            if key.is_some() {
                return Err(ShortcutError::new(format!(
                    "modifiers must appear before the key in {input:?}"
                )));
            }
            modifiers |= modifier;
            continue;
        }
        if key.is_some() {
            return Err(ShortcutError::new(format!(
                "shortcut {input:?} contains more than one key"
            )));
        }
        key = Some(parse_key(token)?);
    }

    let (key, key_label) = key
        .ok_or_else(|| ShortcutError::new(format!("shortcut {input:?} does not contain a key")))?;
    let normalized = format_shortcut(modifiers, key_label);
    Ok(Some(ParsedShortcut {
        modifiers,
        key,
        normalized,
    }))
}

pub fn shortcut_from_key_press(
    text: &str,
    control: bool,
    shift: bool,
    alt: bool,
    meta: bool,
) -> Result<Option<String>, ShortcutError> {
    let Some(key_token) = key_token_from_slint_text(text)? else {
        return Ok(None);
    };
    let mut parts = Vec::new();
    if control {
        parts.push("Ctrl");
    }
    if shift {
        parts.push("Shift");
    }
    if alt {
        parts.push("Alt");
    }
    if meta {
        parts.push("Win");
    }
    parts.push(&key_token);
    let candidate = parts.join("+");
    normalize_shortcut(&candidate).map(Some)
}

fn parse_modifier(token: &str) -> Result<Option<Modifiers>, ShortcutError> {
    let modifier = match token.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Modifiers::CONTROL,
        "shift" => Modifiers::SHIFT,
        "alt" | "option" => Modifiers::ALT,
        "win" | "windows" | "meta" | "super" | "cmd" | "command" => {
            return Err(ShortcutError::new(format!(
                "the Windows key is not supported in shortcut {token:?}"
            )));
        }
        _ => return Ok(None),
    };
    Ok(Some(modifier))
}

fn parse_key(token: &str) -> Result<(Code, &'static str), ShortcutError> {
    let lower = token.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "up" | "uparrow" | "arrowup" => (Code::ArrowUp, "ArrowUp"),
        "down" | "downarrow" | "arrowdown" => (Code::ArrowDown, "ArrowDown"),
        "left" | "leftarrow" | "arrowleft" => (Code::ArrowLeft, "ArrowLeft"),
        "right" | "rightarrow" | "arrowright" => (Code::ArrowRight, "ArrowRight"),
        "space" | "spacebar" => (Code::Space, "Space"),
        "enter" | "return" => (Code::Enter, "Enter"),
        "esc" | "escape" => (Code::Escape, "Escape"),
        "tab" => (Code::Tab, "Tab"),
        "backspace" | "back" => (Code::Backspace, "Backspace"),
        "delete" | "del" => (Code::Delete, "Delete"),
        "insert" | "ins" => (Code::Insert, "Insert"),
        "home" => (Code::Home, "Home"),
        "end" => (Code::End, "End"),
        "pageup" | "pgup" => (Code::PageUp, "PageUp"),
        "pagedown" | "pgdn" => (Code::PageDown, "PageDown"),
        "," | "comma" => (Code::Comma, "Comma"),
        "." | "period" | "dot" => (Code::Period, "Period"),
        "/" | "slash" => (Code::Slash, "Slash"),
        ";" | "semicolon" => (Code::Semicolon, "Semicolon"),
        "'" | "quote" | "apostrophe" => (Code::Quote, "Quote"),
        "[" | "bracketleft" | "leftbracket" => (Code::BracketLeft, "BracketLeft"),
        "]" | "bracketright" | "rightbracket" => (Code::BracketRight, "BracketRight"),
        "\\" | "backslash" => (Code::Backslash, "Backslash"),
        "-" | "minus" => (Code::Minus, "Minus"),
        "=" | "equal" => (Code::Equal, "Equal"),
        "`" | "backquote" | "grave" => (Code::Backquote, "Backquote"),
        _ => parse_alphanumeric_or_function_key(&lower)?,
    };
    Ok(mapped)
}

fn parse_alphanumeric_or_function_key(lower: &str) -> Result<(Code, &'static str), ShortcutError> {
    let (code_name, label) = match lower {
        "0" | "digit0" => ("Digit0", "0"),
        "1" | "digit1" => ("Digit1", "1"),
        "2" | "digit2" => ("Digit2", "2"),
        "3" | "digit3" => ("Digit3", "3"),
        "4" | "digit4" => ("Digit4", "4"),
        "5" | "digit5" => ("Digit5", "5"),
        "6" | "digit6" => ("Digit6", "6"),
        "7" | "digit7" => ("Digit7", "7"),
        "8" | "digit8" => ("Digit8", "8"),
        "9" | "digit9" => ("Digit9", "9"),
        "f1" => ("F1", "F1"),
        "f2" => ("F2", "F2"),
        "f3" => ("F3", "F3"),
        "f4" => ("F4", "F4"),
        "f5" => ("F5", "F5"),
        "f6" => ("F6", "F6"),
        "f7" => ("F7", "F7"),
        "f8" => ("F8", "F8"),
        "f9" => ("F9", "F9"),
        "f10" => ("F10", "F10"),
        "f11" => ("F11", "F11"),
        "f12" => ("F12", "F12"),
        "f13" => ("F13", "F13"),
        "f14" => ("F14", "F14"),
        "f15" => ("F15", "F15"),
        "f16" => ("F16", "F16"),
        "f17" => ("F17", "F17"),
        "f18" => ("F18", "F18"),
        "f19" => ("F19", "F19"),
        "f20" => ("F20", "F20"),
        "f21" => ("F21", "F21"),
        "f22" => ("F22", "F22"),
        "f23" => ("F23", "F23"),
        "f24" => ("F24", "F24"),
        _ => {
            let letter = lower
                .strip_prefix("key")
                .filter(|value| value.len() == 1)
                .unwrap_or(lower);
            if letter.len() == 1 && letter.as_bytes()[0].is_ascii_lowercase() {
                let uppercase = letter.to_ascii_uppercase();
                let label = match uppercase.as_str() {
                    "A" => "A",
                    "B" => "B",
                    "C" => "C",
                    "D" => "D",
                    "E" => "E",
                    "F" => "F",
                    "G" => "G",
                    "H" => "H",
                    "I" => "I",
                    "J" => "J",
                    "K" => "K",
                    "L" => "L",
                    "M" => "M",
                    "N" => "N",
                    "O" => "O",
                    "P" => "P",
                    "Q" => "Q",
                    "R" => "R",
                    "S" => "S",
                    "T" => "T",
                    "U" => "U",
                    "V" => "V",
                    "W" => "W",
                    "X" => "X",
                    "Y" => "Y",
                    "Z" => "Z",
                    _ => unreachable!(),
                };
                return Code::from_str(&format!("Key{uppercase}"))
                    .map(|code| (code, label))
                    .map_err(|_| ShortcutError::new(format!("unsupported key {lower:?}")));
            }
            return Err(ShortcutError::new(format!(
                "unsupported shortcut key {lower:?}"
            )));
        }
    };
    Code::from_str(code_name)
        .map(|code| (code, label))
        .map_err(|_| ShortcutError::new(format!("unsupported shortcut key {lower:?}")))
}

fn format_shortcut(modifiers: Modifiers, key: &str) -> String {
    let mut parts = Vec::with_capacity(4);
    if modifiers.contains(Modifiers::CONTROL) {
        parts.push("Ctrl");
    }
    if modifiers.contains(Modifiers::SHIFT) {
        parts.push("Shift");
    }
    if modifiers.contains(Modifiers::ALT) {
        parts.push("Alt");
    }
    parts.push(key);
    parts.join("+")
}

fn key_token_from_slint_text(text: &str) -> Result<Option<String>, ShortcutError> {
    let Some(character) = text.chars().next() else {
        return Ok(None);
    };
    let token = match character {
        '\u{0008}' => "Backspace",
        '\u{0009}' => "Tab",
        '\u{000a}' => "Enter",
        '\u{001b}' => "Escape",
        '\u{007f}' => "Delete",
        '\u{0010}' | '\u{0011}' | '\u{0012}' | '\u{0013}' | '\u{0015}' | '\u{0016}'
        | '\u{0017}' | '\u{0018}' => return Ok(None),
        '\u{0020}' => "Space",
        '\u{F700}' => "ArrowUp",
        '\u{F701}' => "ArrowDown",
        '\u{F702}' => "ArrowLeft",
        '\u{F703}' => "ArrowRight",
        '\u{F704}' => "F1",
        '\u{F705}' => "F2",
        '\u{F706}' => "F3",
        '\u{F707}' => "F4",
        '\u{F708}' => "F5",
        '\u{F709}' => "F6",
        '\u{F70A}' => "F7",
        '\u{F70B}' => "F8",
        '\u{F70C}' => "F9",
        '\u{F70D}' => "F10",
        '\u{F70E}' => "F11",
        '\u{F70F}' => "F12",
        '\u{F727}' => "Insert",
        '\u{F729}' => "Home",
        '\u{F72B}' => "End",
        '\u{F72C}' => "PageUp",
        '\u{F72D}' => "PageDown",
        '!' => "1",
        '@' => "2",
        '#' => "3",
        '$' => "4",
        '%' => "5",
        '^' => "6",
        '&' => "7",
        '*' => "8",
        '(' => "9",
        ')' => "0",
        '_' => "Minus",
        '+' => "Equal",
        '{' => "BracketLeft",
        '}' => "BracketRight",
        '|' => "Backslash",
        ':' => "Semicolon",
        '"' => "Quote",
        '<' => "Comma",
        '>' => "Period",
        '?' => "Slash",
        '~' => "Backquote",
        ',' => "Comma",
        '.' => "Period",
        '/' => "Slash",
        ';' => "Semicolon",
        '\'' => "Quote",
        '[' => "BracketLeft",
        ']' => "BracketRight",
        '\\' => "Backslash",
        '-' => "Minus",
        '=' => "Equal",
        '`' => "Backquote",
        value if value.is_ascii_alphanumeric() => return Ok(Some(value.to_string())),
        _ => {
            return Err(ShortcutError::new(format!(
                "unsupported captured key {character:?}"
            )));
        }
    };
    Ok(Some(token.to_string()))
}
