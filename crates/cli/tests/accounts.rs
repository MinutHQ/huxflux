//! Several logins for one harness, as an app uses them: a real hub and runner, and only HTTP in between.
#![cfg(target_os = "linux")]

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_testkit::fake_agent::{ARGUMENTS, SWITCH};
use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{Computer, machine, say, until, write_settings};

#[tokio::test(flavor = "multi_thread")]
async fn a_second_login_is_added_used_and_removed() {
    let computer = Computer::new().await;
    let accounts = json!({
        "environment": { "FAKE": "{home}/.fake" }, "login": [".fake/login"],
        "sign_out": "/bin/rm \"$FAKE/login\"",
    });
    let fake = json!({
        "name": "fake", "title": "Fake", "arguments": ARGUMENTS, "environment": { SWITCH: "" },
        "program": std::env::current_exe().unwrap(), "needs": { "folders": { ".fake": {} } },
        "accounts": accounts, "sign_in": "read -r code; echo \"login-$code\" > \"$FAKE/login\"; echo saved",
    });
    write_settings(computer.home.path(), &json!({ "harnesses": [fake] })).await;
    let _hub = computer.start(&["hub"]).await;
    let _runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    let is_known = |all: &Value| {
        let harnesses = all[0]["harnesses"].as_array().into_iter().flatten();
        harnesses.into_iter().any(|one| one["name"] == "fake" && one["accounts"] == true)
    };
    until(&client, "/v1/machines", is_known).await;
    let here = format!("/v1/machines/{machine}");
    let new = json!({ "harness": "fake", "name": "Work" });
    let work = client.post(&format!("{here}/accounts"), &new).await["id"].take();

    let size = json!({ "columns": 80, "rows": 24 });
    let sign_in = json!({ "harness": "fake", "account": work, "size": size });
    let terminal = client.post(&format!("{here}/sign-in"), &sign_in).await;
    assert_eq!(terminal["title"], "Sign in to Fake");
    let terminal = format!("{here}/terminals/{}", terminal["id"].as_str().unwrap());
    client.post(&format!("{terminal}/size"), &json!({ "columns": 100, "rows": 30 })).await;
    client.post(&format!("{terminal}/input"), &json!({ "text": "made-up\r" })).await;
    let (mut events, mut printed) = (client.follow_at(&format!("{terminal}/output")).await, Vec::new());
    while let Some(frame) = events.next().await {
        if frame.kind == "ended" {
            assert_eq!(frame.data["exit"], 0);
            break;
        }
        printed.extend(STANDARD.decode(frame.data["base64"].as_str().unwrap()).unwrap());
    }
    assert!(String::from_utf8_lossy(&printed).contains("saved"));
    let listed = client.get(&format!("{here}/terminals")).await.1;
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(client.send(Method::DELETE, &terminal, &Value::Null).await.0.as_u16(), 204);

    let default = json!({ "machine": machine, "harness": "fake", "account": work });
    assert_eq!(client.send(Method::PUT, "/v1/default-accounts", &default).await.0.as_u16(), 204);
    let agent = crate::support::agent(&client, &machine).await;
    say(&client, &agent, "shell read -r login < $FAKE/login; echo $login").await;
    let path = format!("/v1/agents/{agent}/transcript?limit=200");
    until(&client, &path, |all| all[0]["content"]["text"] == "login-made-up\n[0]").await;
    assert_eq!(client.get(&format!("/v1/agents/{agent}")).await.1["account"], work);

    let account = format!("{here}/accounts/{}", work.as_str().unwrap());
    assert_eq!(client.send(Method::DELETE, &account, &Value::Null).await.0.as_u16(), 204);
    let wrong = client.refused(Method::POST, &format!("{here}/sign-in"), &sign_in).await;
    assert_eq!(wrong, (409, "account_removed".into()));
    let kept = computer.home.path().join("accounts").join(work.as_str().unwrap()).join("login/.fake");
    assert!(!kept.join("login").exists());
}
