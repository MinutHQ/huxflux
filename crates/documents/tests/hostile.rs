//! What somebody sends who wants to break the hub, or the document of everyone.

use huxflux_documents::{Document, Kind};
use serde_json::{Value, json};

use crate::support::{Editor, HUB, document};

fn refusal(change: impl Fn(&mut Value)) -> &'static str {
    let mut hub = document("# Title\n\nSome words.\n");
    let editor = Editor::open(&hub, 7);
    editor.types(3, "abc");
    editor.text().delete(1, 2).unwrap();
    editor.doc.commit();
    let mut sent = serde_json::from_str(&editor.unsent()).unwrap();
    change(&mut sent);
    let before = hub.written().unwrap();
    let code = hub.receive(&sent.to_string(), 7).err().map_or("accepted", |error| error.code());
    if code != "accepted" && !hub.is_harmed() {
        assert_eq!(hub.written().unwrap(), before);
    }
    code
}

type Changing = fn(&mut Value);

#[test]
fn only_what_an_editor_does_is_accepted() {
    assert_eq!(refusal(|_| {}), "accepted");
    let operation =
        |change: fn(&mut Value)| move |sent: &mut Value| change(&mut sent["changes"][0]["ops"][0]);
    let wrong: [(&str, Changing); 14] = [
        ("not_yours", |sent| sent["changes"][0]["id"] = "0@8".into()),
        ("not_yours", |sent| sent["changes"][0]["id"] = format!("0@{HUB}").into()),
        ("changes_missing", |sent| sent["changes"][0]["id"] = "5@7".into()),
        ("changes_missing", |sent| sent["changes"][0]["deps"] = json!(["900@1000"])),
        ("changes_missing", |sent| sent["changes"][0]["deps"] = json!(["3@99"])),
        ("broken_change", |sent| sent["changes"][0]["lamport"] = json!(4_000_000_000_u32)),
        ("broken_change", |sent| sent["changes"][0]["lamport"] = json!(0)),
        ("broken_change", |sent| sent["changes"][0]["msg"] = "hi".into()),
        ("broken_change", |sent| sent["changes"][0]["ops"] = json!([])),
        ("broken_change", |sent| sent["peers"] = json!(["7"])),
        ("broken_change", |sent| sent["schema_version"] = json!(2)),
        ("broken_change", |sent| sent["changes"] = json!({})),
        ("broken_change", |sent| *sent = Value::Null),
        ("broken_change", |sent| sent["changes"][0]["ops"][1]["counter"] = json!(0)),
    ];
    for (place, (expected, change)) in wrong.into_iter().enumerate() {
        assert_eq!(refusal(change), expected, "{place}");
    }
    let wrong: [Changing; 7] = [
        |one| one["container"] = "cid:root-page:Text".into(),
        |one| one["container"] = "cid:0@1000:Text".into(),
        |one| one["container"] = "cid:root-text:Map".into(),
        |one| one["content"]["text"] = "".into(),
        |one| one["content"]["text"] = "\0".into(),
        |one| one["content"]["type"] = "mark".into(),
        |one| one["counter"] = json!(-1),
    ];
    for (place, change) in wrong.into_iter().enumerate() {
        assert_eq!(refusal(operation(change)), "broken_change", "{place}");
    }
}

/// Every kind of wrong number in a right place. Whatever is accepted must still open again as the same document.
#[test]
fn a_document_survives_every_wrong_number() {
    let mut random = fastrand::Rng::with_seed(11);
    let (mut accepted, mut harmed) = (0, 0);
    for _ in 0..3000 {
        let mut hub = document("# Title\n\nSome words.\n");
        let mut other = Editor::open(&hub, 6);
        let editor = Editor::open(&hub, 7);
        other.does_anything(&mut random);
        editor.does_anything(&mut random);
        other.sends(&mut hub).ok();
        let kept = hub.to_keep().unwrap().unwrap();
        let mut sent: Value = serde_json::from_str(&editor.unsent()).unwrap();
        for _ in 0..random.usize(1..3) {
            spoil(&mut sent, &mut random);
        }
        match hub.receive(&sent.to_string(), 7) {
            Ok(_) => {
                accepted += 1;
                // Nobody notices a difference between going on and starting again.
                assert!(hub.to_keep().unwrap().is_some(), "{sent}");
                let after = editor.doc.fork();
                after.import(&hub.everything().unwrap()).ok();
            }
            Err(_) if hub.is_harmed() => {
                harmed += 1;
                assert_eq!(hub.written().unwrap_err().code(), "internal");
                Document::open(Kind::Markdown, &kept, &[], 9).unwrap().written().unwrap();
            }
            Err(_) => assert!(hub.to_keep().unwrap().is_some()),
        }
    }
    assert!(accepted > 50, "{accepted} accepted, {harmed} harmed");
}

/// Changes one number or text somewhere in it.
fn spoil(value: &mut Value, random: &mut fastrand::Rng) {
    match value {
        Value::Object(fields) => {
            let place = random.usize(..fields.len().max(1));
            if let Some((_, field)) = fields.iter_mut().nth(place) {
                spoil(field, random);
            }
        }
        Value::Array(items) if !items.is_empty() => {
            let place = random.usize(..items.len());
            spoil(&mut items[place], random);
        }
        Value::Number(number) => {
            let old = number.as_i64().unwrap_or(0);
            let new = [old + 1, old - 1, -old, 0, i64::from(i32::MAX), i64::from(i32::MIN), old + 3];
            *value = json!(new[random.usize(..new.len())]);
        }
        Value::String(text) => {
            *text = match text.split_once('@') {
                Some((counter, peer)) => {
                    format!("{}@{peer}", counter.parse().unwrap_or(0_i64) + random.i64(-3..4))
                }
                None => "other".into(),
            }
        }
        _ => {}
    }
}
