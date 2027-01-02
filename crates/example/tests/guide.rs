//! Runs the commands of the guide for app builders, and follows its rules with a small client.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    time::Duration,
};

use huxflux_testkit::{Client, Frame};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    program::Program,
    transcript::{entries, follow},
};

const GUIDE: &str = include_str!("../../hub/GUIDE.md");

/// One hub for everything, because its day takes a few seconds.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_follows_the_guide_gets_a_client_that_works() {
    let example = tokio::task::spawn_blocking(|| Program::start(&[])).await.unwrap();
    run_commands(&example).await;
    let client = example.client();
    chat_over_bad_connections(&client).await;
    answer_everything(&client).await;
    tokio::task::spawn_blocking(move || drop(example)).await.unwrap();
}

async fn run_commands(example: &Program) {
    let mut commands = GUIDE.split("```sh\n").skip(1).map(|rest| rest.split("```").next().unwrap());
    assert_eq!(
        commands.next(),
        Some("cargo run -p huxflux-example -- --away\n"),
        "what this test does itself"
    );
    let commands: String = commands.collect();
    let folder = tempfile::tempdir().unwrap();
    let mut shell = tokio::process::Command::new("bash");
    shell.args(["-euxo", "pipefail", "-c", &commands]).current_dir(folder.path());
    shell.envs(example.exports.iter().cloned()).env("NO_PROXY", "127.0.0.1").kill_on_drop(true);
    // Not over a pipe. The command that follows events still has it until the hub ends, and this would wait for that.
    let said = folder.path().join("said.txt");
    let file = File::create(&said).unwrap();
    let mut shell = shell.stdout(file.try_clone().unwrap()).stderr(file).spawn().unwrap();
    let done =
        timeout(Duration::from_secs(20), shell.wait()).await.expect("the commands should end").unwrap();
    assert!(done.success(), "{}", fs::read_to_string(said).unwrap());
}

/// Keeps a chat up to date with nothing but the events, over a connection that breaks after each of them.
async fn chat_over_bad_connections(client: &Client) {
    let machine = client.get("/v1/machines").await.1[0]["id"].take();
    let new = json!({ "harness": "scripted", "machine": machine, "message": { "text": "tools" } });
    let agent = client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    let transcript = format!("/v1/agents/{agent}/transcript");
    let (mut seq, all) = client.get(&transcript).await;
    let mut chat = entries(&all);
    loop {
        let mut events = client.follow(&format!("?after={seq}&topics=agent:{agent}")).await;
        let Frame { kind, data, .. } = events.next().await.unwrap();
        assert!(data["seq"].as_u64().unwrap() > seq, "nothing comes twice");
        seq = data["seq"].as_u64().unwrap();
        follow(&mut chat, &data);
        if kind == "turn.changed" && data["data"]["state"] == "finished" {
            break;
        }
    }
    assert!(chat.len() > 4, "{chat:?}");
    assert_eq!(chat, entries(&client.get(&transcript).await.1));
}

/// Knows nothing about the kinds, as the guide says: it only fills in what the answers ask for.
async fn answer_everything(client: &Client) {
    let (_, needs) = client.get("/v1/needs-you").await;
    let (mut answered, mut asked) = (0, BTreeSet::new());
    for need in needs.as_array().unwrap() {
        assert!(need["since_ms"].as_i64().unwrap() > 0, "{need}");
        let answers = need["answers"].as_array().unwrap();
        let hardest = answers.iter().find(|one| one["inputs"][0]["is_needed"] == true);
        let Some(answer) = hardest.or_else(|| answers.first()) else { continue };
        let mut body = answer["body"].clone();
        for input in answer["inputs"].as_array().unwrap() {
            let at = input["at"].as_str().unwrap();
            let (place, name) = at.rsplit_once('/').unwrap();
            let said = say(client, &input["takes"]).await;
            body.pointer_mut(place).unwrap()[name] = said;
            asked.insert(input["takes"]["kind"].as_str().unwrap().to_owned());
        }
        let method = answer["method"].as_str().unwrap().parse().unwrap();
        let (status, reply) = client.send(method, answer["address"].as_str().unwrap(), &body).await;
        assert!(status.is_success(), "{need}: {body}: {status} {reply}");
        answered += 1;
    }
    assert!(answered > 12, "only {answered}");
    for kind in ["text", "number", "choice", "form", "repository", "new_credential"] {
        assert!(asked.contains(kind), "nothing asks for a {kind}");
    }
}

async fn say(client: &Client, takes: &Value) -> Value {
    let list = match takes["kind"].as_str().unwrap() {
        "text" => return json!("Make it blue"),
        "number" => return takes["at_least"].clone(),
        "choice" => return takes["options"][0]["value"].clone(),
        "form" => {
            let fields = takes["schema"]["properties"].as_object().unwrap().iter();
            return fields.map(|(name, field)| (name.clone(), first_of(field))).collect();
        }
        "repository" => "/v1/repositories",
        // An agent without limits needs this, as its programs have to read the key themselves.
        "new_credential" => {
            let sent_as = json!({ "variable": { "name": "MY_KEY" } });
            return json!({ "name": takes["suggested"]["name"], "hosts": [], "sent_as": sent_as, "secret": "made up" });
        }
        other => panic!("nobody has said anything for {other}"),
    };
    client.get(list).await.1[0]["id"].clone()
}

/// What a user who is in a hurry chooses.
fn first_of(field: &Value) -> Value {
    match field["type"].as_str() {
        Some("boolean") => json!(true),
        Some("number" | "integer") => json!(1),
        Some("array") => json!([]),
        _ => ["/oneOf/0/const", "/enum/0"]
            .into_iter()
            .find_map(|place| field.pointer(place).cloned())
            .unwrap_or_else(|| json!("Blue")),
    }
}
