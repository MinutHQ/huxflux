//! The keys that an agent can press in a browser next to our limits. Those that copy and paste are missing, because
//! the clipboard belongs to the user. Pure.

use serde_json::{Value, json};

use crate::pages_messages::code;

const ALT: u8 = 1;
const CONTROL: u8 = 2;
const META: u8 = 4;
const SHIFT: u8 = 8;

const NAMED: [&str; 14] = [
    "Enter",
    "Tab",
    "Escape",
    "Backspace",
    "Delete",
    "Space",
    "ArrowLeft",
    "ArrowUp",
    "ArrowRight",
    "ArrowDown",
    "PageUp",
    "PageDown",
    "End",
    "Home",
];

/// What the browser has to be told for `name`, such as `Control+a`. Nothing if an agent can't press it.
pub(crate) fn key(name: &str) -> Option<Value> {
    let mut words: Vec<_> = name.split('+').collect();
    let key = words.pop()?;
    let mut with = 0;
    for word in words {
        with |= match word {
            "Alt" => ALT,
            "Control" => CONTROL,
            "Meta" => META,
            "Shift" => SHIFT,
            _ => return None,
        };
    }
    let is_plain = with & !SHIFT == 0;
    let mut letters = key.chars();
    let letter = letters.next().filter(|_| letters.next().is_none());
    let mut pressed = match letter {
        None if NAMED.contains(&key) => {
            let (name, number) = if key == "Space" { (" ", 32) } else { (key, code(key, None)) };
            json!({ "key": name, "code": key, "windowsVirtualKeyCode": number, "modifiers": with })
        }
        Some(letter) if letter.is_ascii_alphanumeric() => {
            let is_all = letter.eq_ignore_ascii_case(&'a') && [CONTROL, META].contains(&with);
            if !is_plain && !is_all {
                return None;
            }
            let of = if letter.is_ascii_digit() { "Digit" } else { "Key" };
            let place = format!("{of}{}", letter.to_ascii_uppercase());
            json!({ "key": key, "code": place, "windowsVirtualKeyCode": code(key, Some(letter)), "modifiers": with })
        }
        _ => return None,
    };
    let text = match key {
        "Enter" => Some("\r"),
        "Space" => Some(" "),
        _ => letter.map(|_| key),
    };
    if let (true, Some(text), Some(pressed)) = (is_plain, text, pressed.as_object_mut()) {
        pressed.insert("text".into(), text.into());
    }
    Some(pressed)
}

/// On a Mac, the system tells programs what a key does in a text, and not the browser itself. So this says it.
pub(crate) fn edits(pressed: &Value) -> Vec<String> {
    let with = pressed["modifiers"].as_u64().unwrap_or_default();
    let has = |one: u8| with & u64::from(one) != 0;
    let key = pressed["key"].as_str().unwrap_or_default();
    if key.eq_ignore_ascii_case("a") && (has(CONTROL) || has(META)) {
        return vec!["selectAll".into()];
    }
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let edit = match key {
        "Backspace" if has(META) => "deleteToBeginningOfLine",
        "Backspace" if has(ALT) => "deleteWordBackward",
        "Backspace" => "deleteBackward",
        "Delete" if has(ALT) => "deleteWordForward",
        "Delete" => "deleteForward",
        "ArrowLeft" if has(META) => "moveToLeftEndOfLine",
        "ArrowLeft" if has(ALT) => "moveWordLeft",
        "ArrowLeft" => "moveLeft",
        "ArrowRight" if has(META) => "moveToRightEndOfLine",
        "ArrowRight" if has(ALT) => "moveWordRight",
        "ArrowRight" => "moveRight",
        "ArrowUp" if has(META) => "moveToBeginningOfDocument",
        "ArrowUp" => "moveUp",
        "ArrowDown" if has(META) => "moveToEndOfDocument",
        "ArrowDown" => "moveDown",
        "Home" if has(SHIFT) => "moveToBeginningOfDocument",
        "Home" => return vec!["scrollToBeginningOfDocument".into()],
        "End" if has(SHIFT) => "moveToEndOfDocument",
        "End" => return vec!["scrollToEndOfDocument".into()],
        "PageUp" => return vec!["scrollPageUp".into()],
        "PageDown" => return vec!["scrollPageDown".into()],
        "z" | "Z" if has(META) => return vec![if has(SHIFT) { "redo" } else { "undo" }.into()],
        _ => return Vec::new(),
    };
    let selects = has(SHIFT) && edit.starts_with("move");
    vec![if selects { format!("{edit}AndModifySelection") } else { edit.into() }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clipboard_and_the_browsers_own_keys_are_missing() {
        for name in [
            "Control+c",
            "Control+v",
            "Meta+v",
            "Meta+x",
            "Control+Shift+v",
            "Control+o",
            "Control+u",
            "Control+s",
            "Meta+a+b",
            "Alt+d",
            "F12",
            "",
            "+",
            "Insert",
            "é",
            "Hyper+a",
        ] {
            assert_eq!(key(name), None, "{name}");
        }
    }

    #[test]
    fn a_key_types_what_it_says() {
        let pressed = |name: &str| {
            let key = key(name).unwrap();
            (key["text"].as_str().map(ToOwned::to_owned), key["windowsVirtualKeyCode"].as_u64().unwrap())
        };
        assert_eq!(pressed("Enter"), (Some("\r".into()), 13));
        assert_eq!(pressed("Shift+A"), (Some("A".into()), 65));
        assert_eq!(pressed("7"), (Some("7".into()), 55));
        assert_eq!(pressed("Space"), (Some(" ".into()), 32));
        assert_eq!(pressed("Alt+ArrowLeft"), (None, 37));
        assert_eq!(pressed("Control+a"), (None, 65));
        assert_eq!(edits(&key("Control+a").unwrap()), ["selectAll"]);
        let moves = edits(&key("Shift+ArrowLeft").unwrap());
        let expected: &[&str] = if cfg!(target_os = "macos") { &["moveLeftAndModifySelection"] } else { &[] };
        assert_eq!(moves, expected);
    }
}
