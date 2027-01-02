//! Whether the example data is as the API describes itself. Apps make their types from that description.

use std::{collections::BTreeSet, fs, path::PathBuf};

use boon::{Compiler, Schemas};
use serde_json::{Value, json};

use crate::transcript::{entries, follow};

const DESCRIPTION: &str = include_str!("../../hub/openapi.json");
const KNOWN_ENTRY: &str = "/components/schemas/KnownEntry";

fn data(file: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data").join(file);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn read(file: &str) -> Value {
    serde_json::from_str(&data(file)).unwrap()
}

/// The path in the description that fits this request, such as `/v1/agents/{id}`.
fn described(api: &Value, get: &str) -> String {
    let path = get.split('?').next().unwrap();
    let fits = |known: &str| {
        let (known, path): (Vec<_>, Vec<_>) = (known.split('/').collect(), path.split('/').collect());
        known.len() == path.len()
            && known.iter().zip(path).all(|(known, part)| known.starts_with('{') || *known == part)
    };
    let mut known: Vec<_> = api["paths"].as_object().unwrap().keys().filter(|known| fits(known)).collect();
    known.sort_by_key(|known| known.matches('{').count());
    (*known.first().unwrap_or_else(|| panic!("{get} isn't described"))).clone()
}

/// What is wrong with each of these, by the schema at a place in the description.
fn wrong<'a>(api: &Value, all: impl IntoIterator<Item = (String, &'a str, Value)>) -> Vec<String> {
    let (mut compiler, mut schemas) = (Compiler::new(), Schemas::new());
    compiler.add_resource("api.json", api.clone()).unwrap();
    let mut wrong = Vec::new();
    for (place, name, value) in all {
        let schema = compiler.compile(&format!("api.json#{place}"), &mut schemas).unwrap();
        if let Err(error) = schemas.validate(&value, schema) {
            wrong.push(format!("{name}: {error:#}"));
        }
    }
    wrong
}

#[test]
fn every_answer_is_as_described() {
    let api: Value = serde_json::from_str(DESCRIPTION).unwrap();
    let index = read("index.json");
    let all = index.as_array().unwrap().iter().map(|one| {
        let (file, get) = (one["file"].as_str().unwrap(), one["get"].as_str().unwrap());
        let path = described(&api, get)
            .replace('~', "~0")
            .replace('/', "~1")
            .replace('{', "%7B")
            .replace('}', "%7D");
        let place = format!("/paths/{path}/get/responses/200/content/application~1json/schema");
        (place, file, read(file))
    });
    let wrong = wrong(&api, all);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What stays open in the answers themselves, because newer hubs have more.
#[test]
fn every_entry_and_question_is_as_described() {
    let api: Value = serde_json::from_str(DESCRIPTION).unwrap();
    let index = read("index.json");
    let files: Vec<_> = index.as_array().unwrap().iter().map(|one| one["file"].as_str().unwrap()).collect();
    let (mut all, mut kinds) = (Vec::new(), BTreeSet::new());
    for file in files {
        let place = match file.rsplit('/').next().unwrap() {
            "transcript.json" => KNOWN_ENTRY,
            "questions.json" => "/components/schemas/KnownQuestion",
            _ => continue,
        };
        for one in read(file)["data"].as_array().unwrap() {
            let one = if place == KNOWN_ENTRY { one } else { &one["content"] };
            kinds.insert(one["kind"].as_str().unwrap().to_owned());
            all.push((place.to_owned(), file, one.clone()));
        }
    }
    let wrong = wrong(&api, all);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for kind in ["message", "text", "thinking", "tool_call", "plan", "content", "permission", "form"] {
        assert!(kinds.contains(kind), "{kind} is missing in the example data");
    }
}

#[test]
fn every_kind_of_need_is_in_the_example_data() {
    let api: Value = serde_json::from_str(DESCRIPTION).unwrap();
    let needs = read("full/needs-you.json");
    let kinds: Vec<_> = needs["data"].as_array().unwrap().iter().map(|need| &need["kind"]).collect();
    for kind in api["components"]["schemas"]["NeedKind"]["enum"].as_array().unwrap() {
        assert!(kinds.contains(&kind), "{kind} is missing");
    }
}

#[test]
fn the_recorded_events_come_in_order() {
    let api: Value = serde_json::from_str(DESCRIPTION).unwrap();
    let text = data("events.sse");
    let mut last = 0;
    let mut events = Vec::new();
    for frame in text.split("\n\n").filter(|frame| !frame.is_empty()) {
        let (id, rest) = frame.strip_prefix("id: ").unwrap().split_once("\nevent: ").unwrap();
        let (kind, data) = rest.split_once("\ndata: ").unwrap();
        let event: Value = serde_json::from_str(data).unwrap();
        assert_eq!((&event["seq"], &event["type"]), (&json!(id.parse::<u64>().unwrap()), &json!(kind)));
        assert!(event["seq"].as_u64().unwrap() > last, "{frame}");
        last = event["seq"].as_u64().unwrap();
        for schema in ["Event", "KnownEvent"] {
            events.push((format!("/components/schemas/{schema}"), "events.sse", event.clone()));
        }
        if kind == "entry.added" || kind == "entry.changed" {
            events.push((KNOWN_ENTRY.to_owned(), "events.sse", event["data"].clone()));
        }
    }
    assert!(events.len() > 300);
    let wrong = wrong(&api, events);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// So an app that loaded a chat once only needs the events.
#[test]
fn the_events_of_a_chat_make_its_transcript() {
    let events = data("events.sse");
    let events = events.lines().filter_map(|line| line.strip_prefix("data: "));
    let events: Vec<Value> = events.map(|event| serde_json::from_str(event).unwrap()).collect();
    for (chat, is_new) in [("dark-mode", false), ("leader", true), ("worker", true), ("being-written", true)]
    {
        let agent = read(&format!("day/chats/{chat}/agent.json"));
        let topic = format!("agent:{}", agent["data"]["id"].as_str().unwrap());
        let mut chat_now = if is_new { Vec::new() } else { saved("morning", chat) };
        for event in events.iter().filter(|event| event["topic"] == topic.as_str()) {
            follow(&mut chat_now, event);
        }
        assert_eq!(chat_now, saved("day", chat), "{chat}");
    }
}

fn saved(when: &str, chat: &str) -> Vec<Value> {
    entries(&read(&format!("{when}/chats/{chat}/transcript.json"))["data"])
}
