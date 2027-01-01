//! What somebody sends who wants to break the hub, or the document of everyone.

use huxflux_documents::{Document, Kind};
use serde_json::{Value, json};

use crate::{
    pages::page,
    support::{Editor, HUB, document},
};

const PAGE: &str =
    "<section><p>One <b>two</b></p><svg></svg></section><ul><li>A<li>B</ul><p style='color: red'>C</p>";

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
    survives(3_000, || document("# Title\n\nSome words.\n"), Editor::does_anything);
}

#[test]
fn a_page_survives_every_wrong_number() {
    survives(1_200, || page(PAGE), Editor::changes_a_page);
}

fn survives(times: usize, document: fn() -> Document, work: fn(&Editor, &mut fastrand::Rng)) {
    let mut random = fastrand::Rng::with_seed(11);
    let (mut accepted, mut harmed) = (0, 0);
    for _ in 0..times {
        let mut hub = document();
        let mut other = Editor::open(&hub, 6);
        let editor = Editor::open(&hub, 7);
        work(&other, &mut random);
        work(&editor, &mut random);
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
                Document::open(hub.kind(), &kept, &[], 9).unwrap().written().unwrap();
            }
            Err(_) => assert!(hub.to_keep().unwrap().is_some()),
        }
    }
    assert!(accepted > 50, "{accepted} accepted, {harmed} harmed");
}

fn refused_page(change: impl Fn(&Editor)) -> &'static str {
    let mut hub = page(PAGE);
    let mut editor = Editor::open(&hub, 1);
    change(&editor);
    let code = editor.sends(&mut hub).err().map_or("accepted", |error| error.code());
    if code != "accepted" {
        assert_eq!(hub.written().unwrap(), PAGE);
    }
    code
}

/// Everything here is right for Loro, and not for a page.
#[test]
fn only_what_an_editor_of_pages_does_is_accepted() {
    let sets = |part: &'static str, key: &'static str, value: &'static str| {
        move |editor: &Editor| editor.sets(editor.part(part), key, Some(value))
    };
    for (part, key, value) in [
        ("One", "s:color", "red"),
        ("One", "s:background-color", "rgb(1 2 3 / 50%)"),
        ("One", "a:title", "\"><script>"),
        ("One", "o", "<h2 class=x>"),
        ("One", "c", " </h2>"),
        ("One", "b", "\n <!-- a -->"),
    ] {
        assert_eq!(refused_page(sets(part, key, value)), "accepted", "{key} {value}");
    }
    for (part, key, value) in [
        ("One", "a:onclick", "alert(1)"),
        ("One", "a:style", "color: red"),
        ("One", "a:href", "javascript:alert(1)"),
        ("One", "a:href", " java\nscript:alert(1)"),
        ("One", "s:position", "fixed"),
        ("One", "s:color", "red; position: fixed"),
        ("One", "s:background-image", "url(https://elsewhere)"),
        ("One", "s:background-color", "url(https://elsewhere)"),
        ("One", "s:color", "red} body {"),
        ("One", "o", "<p><script>"),
        ("One", "o", "<script>"),
        ("One", "o", "p"),
        ("One", "c", "</p><script>"),
        ("One", "b", "words"),
        ("One", "b", "<!-- never ends"),
        ("One", "x", "<script>1</script>"),
        ("One", "t", "no text"),
        ("One", "other", "x"),
    ] {
        assert_eq!(refused_page(sets(part, key, value)), "broken_change", "{key} {value}");
    }
    let about = |editor: &Editor| editor.tree().get_meta(editor.part("One")).unwrap();
    let wrong: [fn(&Editor); 5] = [
        |editor| drop(editor.doc.get_map("around").insert("head", "<script>")),
        |editor| drop(editor.doc.get_text("text").insert(0, "x")),
        |editor| drop(editor.doc.get_tree("other").create(None)),
        |editor| drop(editor.tree().get_meta(editor.part("One")).unwrap().insert("o", 5)),
        |editor| {
            let about = editor.tree().get_meta(editor.part("One")).unwrap();
            drop(about.insert_container("t", loro::LoroText::new()));
        },
    ];
    for (place, change) in wrong.into_iter().enumerate() {
        let change = |editor: &Editor| {
            change(editor);
            editor.doc.commit();
        };
        assert_eq!(refused_page(change), "broken_change", "{place}");
    }
    assert!(about(&Editor::open(&page(PAGE), 1)).get("o").is_some());
}

#[test]
fn a_part_only_goes_to_a_place_that_loro_can_go_on_with() {
    let sent = |place: &str| {
        let mut hub = page(PAGE);
        let editor = Editor::open(&hub, 7);
        editor.moves_after(editor.part("<section"), editor.part("<ul"));
        let mut sent: Value = serde_json::from_str(&editor.unsent()).unwrap();
        let operation = &mut sent["changes"][0]["ops"][0]["content"]["fractional_index"];
        assert!(operation.is_string(), "{operation}");
        *operation = place.into();
        hub.receive(&sent.to_string(), 7).map_or_else(|error| error.code(), |_| "accepted")
    };
    assert_eq!(sent("8180"), "accepted");
    for wrong in ["", "81", "8081", "zz", &"8".repeat(6_000)] {
        assert_eq!(sent(wrong), "broken_change", "{wrong:.9}");
    }
}

/// Somebody nests parts as deep as they can. Writing the page must not need more and more of the stack.
#[test]
fn endless_nesting_harms_nobody() {
    let mut hub = page(PAGE);
    let mut editor = Editor::open(&hub, 1);
    let mut parent = loro::TreeParentId::Root;
    for _ in 0..5_000 {
        parent = editor.adds(parent, 0, "div", "").into();
    }
    let sent = editor.sends(&mut hub);
    let end = hub.written().unwrap();
    assert!(sent.is_err() || end.matches("<div>").count() == 5_000);
    hub.merge(&end, &end.replace("One", "1")).unwrap();
    assert!(hub.written().unwrap().contains("<p>1 <b>"));
    let saved = hub.to_keep().unwrap().unwrap();
    Document::open(Kind::Html, &saved, &[], 9).unwrap().written().unwrap();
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
