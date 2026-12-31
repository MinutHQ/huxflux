//! What a plugin adds, used the way everything else is used.
#![cfg(target_os = "linux")]

use std::{fs, path::Path};

use crate::support::{Computer, SOON, install, machine, say, transcript, until};
use huxflux_testkit::{
    Client,
    fake_agent::{ARGUMENTS, SWITCH},
};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

const PROGRAM: &str = r#"
import json, os, sys

def pull(number):
    return {
        "number": number, "url": f"https://code.example.com/me/app/-/pulls/{number}", "title": "From a plugin",
        "state": "open", "author": "me", "from": "me/app", "line": "work", "commit": "abc", "base": "main",
        "created_at_ms": 1, "updated_at_ms": 2, "closed_at_ms": None,
    }

def details(number):
    merge = {"mergeable": "yes", "reasons": [], "note": None}
    return {"summary": pull(number), "merge": merge, "checks": [], "reviews": [], "threads": [], "comments": []}

def answer(method, params):
    if method == "initialize":
        global data
        data = params["data"]
        return {"protocol": 1, "id": params["id"]}
    if method == "notifications/send":
        with open(os.path.join(data, "sent"), "a") as sent:
            sent.write(params["address"]["topic"] + " " + params["content"]["title"] + "\n")
        return {}
    if method == "code_host/repository":
        if not params["repository"]:
            raise ValueError("Which one?")
        return {"result": {"name": params["repository"], "parent": None, "main_line": "main"}}
    if method == "code_host/changes":
        return {"result": {"pulls": [pull(7)], "cursor": "1", "is_complete": True}}
    if method == "code_host/details":
        return {"result": [details(number) for number in params["numbers"] + [99]]}
    raise ValueError(method)

for line in sys.stdin:
    request = json.loads(line)
    if "id" in request:
        try:
            reply = {"result": answer(request["method"], request.get("params"))}
        except Exception as error:
            reply = {"error": {"code": 1, "message": repr(error)}}
        print(json.dumps({"id": request["id"], **reply}), flush=True)
"#;

fn write_plugin(folder: &Path) {
    let program = std::env::current_exe().unwrap().to_str().unwrap().to_owned();
    let manifest = format!(
        r#"
        id = "acme.all"
        name = "All"
        version = "1"
        protocol = 1
        server.command = ["python3", "all.py"]
        notifications.fields = ["topic"]

        [code_host]
        address = "https://code.example.com"
        name = "Code"
        pull = "merge request"
        pull_path = "/{{repository}}/-/pulls/{{number}}"

        [[harnesses]]
        name = "acme-all"
        title = "Acme"
        program = {program:?}
        arguments = {ARGUMENTS:?}
        environment = {{ {SWITCH} = "" }}
        needs = {{}}
        "#
    );
    fs::write(folder.join("plugin.toml"), manifest).unwrap();
    fs::write(folder.join("all.py"), PROGRAM).unwrap();
}

async fn sends_notifications(client: &Client, computer: &Computer) {
    let new = |address: Value| json!({ "name": "phone", "way": "acme.all", "address": address });
    let devices = "/v1/notifications/devices";
    let refused = client.refused(Method::POST, devices, &new(json!({ "other": "a" }))).await;
    assert_eq!(refused, (400, "invalid_address".into()));
    let device = client.post(devices, &new(json!({ "topic": "mine" }))).await["id"].take();
    client.post(&format!("{devices}/{}/test", device.as_str().unwrap()), &json!({})).await;
    let sent = computer.home.path().join("hub/plugins/data/acme.all/sent");
    let waiting = async {
        while fs::read_to_string(&sent).unwrap_or_default().trim() != "mine Huxflux" {
            sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    timeout(SOON, waiting).await.expect("the plugin should send it");
}

async fn answers_for_its_code_host(client: &Client, agent: &str) {
    let url = "https://code.example.com/me/app/-/pulls/7";
    client.post("/v1/pulls/link", &json!({ "agent": agent, "url": url })).await;
    let pulls = until(client, "/v1/pulls", |pulls| pulls[0]["summary"]["title"] == "From a plugin").await;
    assert_eq!((pulls.as_array().unwrap().len(), &pulls[0]["number"]), (1, &json!(7)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_adds_a_coding_agent_a_code_host_and_a_way_to_notify() {
    let computer = Computer::new().await;
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    let folder = tempfile::tempdir().unwrap();
    write_plugin(folder.path());
    let checked = computer.command(&["plugin", "check"]).arg(folder.path()).output().await.unwrap();
    let checked = String::from_utf8(checked.stdout).unwrap();
    assert!(checked.contains("ok     it refuses a repository without a name"), "{checked}");
    assert!(!checked.contains("wrong"), "{checked}");
    let plugin = install(&client, folder.path(), "acme.all").await;
    assert_eq!(plugin["problem"], json!(null));
    let _runner = computer.start(&["runner"]).await;
    let machine = machine(&client).await;

    let has_agent = |machines: &Value| {
        let harnesses = machines[0]["harnesses"].as_array().unwrap();
        harnesses.iter().any(|one| one["name"] == "acme-all" && one["installed"] == true)
    };
    until(&client, "/v1/machines", has_agent).await;
    let new = json!({ "name": "worker", "harness": "acme-all", "machine": machine });
    let agent = client.post("/v1/agents", &new).await["id"].as_str().unwrap().to_owned();
    say(&client, &agent, "say hello").await;
    until(&client, &format!("/v1/agents/{agent}"), |agent| agent["activity"] == "idle").await;
    let said = transcript(&client, &agent).await;
    assert!(said.contains(&("text".into(), "hello".into())), "{said:?}");

    until(&client, "/v1/code-hosts", |hosts| hosts.as_array().unwrap().len() == 2).await;
    answers_for_its_code_host(&client, &agent).await;
    sends_notifications(&client, &computer).await;

    client.post("/v1/plugins/acme.all", &json!({ "on": false })).await;
    until(&client, "/v1/machines", |machines| !has_agent(machines)).await;
    until(&client, "/v1/code-hosts", |hosts| hosts.as_array().unwrap().len() == 1).await;
}
