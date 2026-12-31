//! What the driver's stream says and understands. Pure.

use huxflux_protocol::{Click, Finger, Key, Modifiers, MouseButton, Picture, ScreenInput, TouchPhase};
use serde::Deserialize;
use serde_json::{Value, json};

/// Much more than a picture of the largest size needs.
const LARGEST_PICTURE: usize = 4 * 1024 * 1024;
const LONGEST_ADDRESS: usize = 2000;
const LARGEST_SIDE: f64 = 20_000.0;

#[derive(Debug, PartialEq)]
pub(crate) enum News {
    Picture { number: u64, picture: Picture },
    Address(String),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Said {
    #[serde(rename_all = "camelCase")]
    Frame {
        seq: u64,
        data: String,
        metadata: Size,
    },
    Url {
        url: String,
    },
    Tabs {
        tabs: Vec<Tab>,
    },
    /// Such as what the page logs, and the agent's commands with what it typed.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Size {
    device_width: f64,
    device_height: f64,
}

#[derive(Deserialize)]
struct Tab {
    active: bool,
    url: String,
}

/// A browser that a page has taken over could say anything, so only what is expected goes on to clients.
pub(crate) fn heard(text: &str) -> Option<News> {
    match serde_json::from_str(text).ok()? {
        Said::Frame { seq, data, metadata } => {
            let is_base64 = |byte: u8| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte);
            // How every JPEG starts.
            let is_jpeg = data.starts_with("/9j/") && data.bytes().all(is_base64);
            let side = |side: f64| (1.0..=LARGEST_SIDE).contains(&side).then(|| side.round());
            let (width, height) = (side(metadata.device_width)?, side(metadata.device_height)?);
            (is_jpeg && data.len() <= LARGEST_PICTURE).then(|| News::Picture {
                number: seq,
                picture: Picture {
                    width: whole(width),
                    height: whole(height),
                    media_type: "image/jpeg".into(),
                    base64: data,
                },
            })
        }
        Said::Url { url } => Some(News::Address(short(&url))),
        Said::Tabs { tabs } => {
            tabs.into_iter().find(|tab| tab.active).map(|tab| News::Address(short(&tab.url)))
        }
        Said::Other => None,
    }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "its range was checked")]
fn whole(side: f64) -> u32 {
    side as u32
}

fn short(address: &str) -> String {
    address.chars().filter(|c| !c.is_control()).take(LONGEST_ADDRESS).collect()
}

pub(crate) fn seen(number: u64) -> String {
    json!({ "type": "ack", "seq": number }).to_string()
}

/// One input can be many messages, because text is typed letter by letter.
pub(crate) fn messages(input: &ScreenInput) -> Vec<String> {
    let all = match input {
        ScreenInput::Move { x, y, held } => {
            let button = held.map_or("none", button);
            vec![
                json!({ "type": "input_mouse", "eventType": "mouseMoved", "x": x, "y": y, "button": button }),
            ]
        }
        ScreenInput::Press(at) => vec![click("mousePressed", at)],
        ScreenInput::Release(at) => vec![click("mouseReleased", at)],
        ScreenInput::Scroll { x, y, right, down } => vec![json!({
            "type": "input_mouse", "eventType": "mouseWheel", "x": x, "y": y, "deltaX": right, "deltaY": down,
        })],
        ScreenInput::Touch { phase, fingers } => {
            let kind = match phase {
                TouchPhase::Start => "touchStart",
                TouchPhase::Move => "touchMove",
                TouchPhase::End => "touchEnd",
                TouchPhase::Cancel => "touchCancel",
            };
            let points = (0..).zip(fingers).map(|(id, Finger { x, y })| json!({ "x": x, "y": y, "id": id }));
            vec![
                json!({ "type": "input_touch", "eventType": kind, "touchPoints": points.collect::<Vec<_>>() }),
            ]
        }
        ScreenInput::KeyDown(key) => vec![pressed("keyDown", key)],
        ScreenInput::KeyUp(key) => vec![pressed("keyUp", key)],
        // Those are for the driver itself.
        ScreenInput::Open { .. } | ScreenInput::Back | ScreenInput::Accept { .. } | ScreenInput::Dismiss => {
            Vec::new()
        }
        ScreenInput::Text { text } => text.0.replace("\r\n", "\n").chars().flat_map(typed).collect(),
    };
    all.iter().map(Value::to_string).collect()
}

fn button(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Left => "left",
        MouseButton::Middle => "middle",
        MouseButton::Right => "right",
    }
}

fn click(kind: &str, Click { x, y, button: which, clicks, with }: &Click) -> Value {
    json!({
        "type": "input_mouse", "eventType": kind, "x": x, "y": y,
        "button": button(*which), "clickCount": clicks, "modifiers": bits(*with),
    })
}

/// As the browser's own protocol counts them.
fn bits(Modifiers { shift, control, alt, meta }: Modifiers) -> u8 {
    u8::from(alt) | u8::from(control) << 1 | u8::from(meta) << 2 | u8::from(shift) << 3
}

fn typed(letter: char) -> Vec<Value> {
    let named = |name: &str| {
        let key = Key { key: huxflux_protocol::Typed(name.into()), with: Modifiers::default() };
        vec![pressed("keyDown", &key), pressed("keyUp", &key)]
    };
    match letter {
        '\n' | '\r' => named("Enter"),
        '\t' => named("Tab"),
        _ => vec![json!({ "type": "input_keyboard", "eventType": "char", "text": letter.to_string() })],
    }
}

fn pressed(kind: &str, Key { key, with }: &Key) -> Value {
    let name = key.0.as_str();
    let mut letters = name.chars();
    let letter = letters.next().filter(|_| letters.next().is_none());
    let mut message = json!({
        "type": "input_keyboard", "eventType": kind, "key": name,
        "windowsVirtualKeyCode": code(name, letter), "modifiers": bits(*with),
    });
    let is_shortcut = with.control || with.alt || with.meta;
    let text = match (letter, name) {
        (Some(letter), _) if !is_shortcut => Some(letter.to_string()),
        (None, "Enter") => Some("\r".into()),
        _ => None,
    };
    if let (Some(text), Some(message), "keyDown") = (text, message.as_object_mut(), kind) {
        message.insert("text".into(), text.into());
    }
    message
}

/// Pages and the browser itself still go by these numbers. 0 is a key without one.
fn code(name: &str, letter: Option<char>) -> u32 {
    if let Some(letter) = letter {
        let letter = letter.to_ascii_uppercase();
        return if letter.is_ascii_alphanumeric() || letter == ' ' { letter.into() } else { 0 };
    }
    match name {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Shift" => 16,
        "Control" => 17,
        "Alt" => 18,
        "Escape" => 27,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Delete" => 46,
        "Meta" => 91,
        _ => match name.strip_prefix('F').and_then(|number| number.parse::<u32>().ok()) {
            Some(number @ 1..=12) => 111 + number,
            _ => 0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(data: &str, width: f64) -> String {
        let metadata = json!({ "deviceWidth": width, "deviceHeight": 577, "timestamp": 1 });
        json!({ "type": "frame", "seq": 41, "data": data, "metadata": metadata }).to_string()
    }

    #[test]
    fn only_pictures_and_addresses_go_on() {
        let Some(News::Picture { number: 41, picture }) = heard(&frame("/9j/4AAQ", 1280.0)) else { panic!() };
        assert_eq!((picture.width, picture.height, picture.base64.as_str()), (1280, 577, "/9j/4AAQ"));
        for (data, width) in [
            ("PHN2Zz4=", 1280.0),
            ("/9j/\"><script>", 1280.0),
            ("/9j/4AAQ", 0.0),
            ("/9j/4AAQ", 1e9),
            (format!("/9j/{}", "A".repeat(LARGEST_PICTURE)).as_str(), 1280.0),
        ] {
            assert_eq!(heard(&frame(data, width)), None);
        }
        let tabs = r#"{ "type": "tabs", "tabs": [{ "active": false, "url": "a" }, { "active": true, "url": "b" }] }"#;
        assert_eq!(heard(tabs), Some(News::Address("b".into())));
        assert_eq!(heard(r#"{ "type": "url", "url": "c\u0000" }"#), Some(News::Address("c".into())));
        for other in [
            r#"{ "type": "command", "params": { "value": "hunter2" } }"#,
            r#"{ "type": "result", "data": {} }"#,
            r#"{ "type": "console", "text": "hunter2" }"#,
            "[]",
            "",
        ] {
            assert_eq!(heard(other), None, "{other}");
        }
    }

    fn sent(input: &str) -> Vec<Value> {
        let input = serde_json::from_str(input).unwrap();
        messages(&input).iter().map(|message| serde_json::from_str(message).unwrap()).collect()
    }

    #[test]
    fn a_shortcut_types_nothing() {
        let key = |input| {
            let all = sent(input);
            let [key] = all.as_slice() else { panic!("{all:?}") };
            (key["text"].clone(), key["windowsVirtualKeyCode"].clone(), key["modifiers"].clone())
        };
        let shift = r#"{ "type": "key_down", "key": "A", "with": { "shift": true } }"#;
        assert_eq!(key(shift), (json!("A"), json!(65), json!(8)));
        let control = r#"{ "type": "key_down", "key": "a", "with": { "control": true } }"#;
        assert_eq!(key(control), (Value::Null, json!(65), json!(2)));
        assert_eq!(key(r#"{ "type": "key_up", "key": "a" }"#).0, Value::Null);
        assert_eq!(key(r#"{ "type": "key_down", "key": "Enter" }"#), (json!("\r"), json!(13), json!(0)));
        assert_eq!(key(r#"{ "type": "key_down", "key": "F5" }"#).1, json!(116));
        assert_eq!(key(r#"{ "type": "key_down", "key": "ArrowUp" }"#), (Value::Null, json!(38), json!(0)));
    }

    #[test]
    fn text_comes_letter_by_letter() {
        let all = sent(r#"{ "type": "text", "text": "é👍\r\n" }"#);
        let kinds: Vec<_> =
            all.iter().map(|one| (one["eventType"].as_str().unwrap(), &one["text"])).collect();
        assert_eq!(
            kinds,
            [
                ("char", &json!("é")),
                ("char", &json!("👍")),
                ("keyDown", &json!("\r")),
                ("keyUp", &Value::Null)
            ]
        );
    }
}
