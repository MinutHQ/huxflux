use crate::support::{Computer, agent, machine, say, transcript, until};
use reqwest::Method;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn every_app_sees_the_commands_and_runs_them_also_after_a_restart() {
    let computer = Computer::with("commands").await;
    let mut hub = computer.start(&["hub"]).await;
    let mut runner = computer.start(&["runner"]).await;
    let client = computer.client().await;
    let machine = machine(&client).await;
    let place = format!("/v1/commands?harness=fake&machine={machine}");
    let nothing = json!({ "harness": "fake", "from": null, "seen_at_ms": null, "commands": [] });
    assert_eq!(client.get(&place).await.1, nothing);

    let agent = agent(&client, &machine).await;
    let topic = format!("?topics=agent:{agent}");
    let (mut first, mut second) = (client.follow(&topic).await, client.follow(&topic).await);
    say(&client, &agent, "say hi").await;
    for app in [&mut first, &mut second] {
        while app.next().await.unwrap().kind != "agent.commands_changed" {}
    }
    let path = format!("/v1/agents/{agent}");
    let (_, known) = client.get(&format!("{path}/commands")).await;
    let command = |name: &str| json!({ "name": name, "description": format!("Does {name}"), "hint": "[what]", "source": "repository", "is_skill": false });
    assert_eq!(
        (&known["from"], &known["commands"]),
        (&json!("agent"), &json!([command("review"), command("compact")]))
    );
    assert_eq!(client.get(&place).await.1["from"], "same_repository");
    until(&client, &path, |agent| agent["activity"] == "idle").await;

    runner.kill().await.unwrap();
    hub.kill().await.unwrap();
    let _hub = computer.start(&["hub"]).await;
    let client = computer.client().await;
    assert_eq!(client.get(&format!("{path}/commands")).await.1, known, "nothing runs now");
    let _runner = computer.start(&["runner"]).await;
    let wrong = json!({ "text": "review", "command": "always" });
    let refused = client.refused(Method::POST, &format!("{path}/messages"), &wrong).await;
    assert_eq!(refused, (400, "not_a_command".into()));
    say(&client, &agent, "/review it").await;
    say(&client, &agent, "/reviewers are missing").await;
    let ended = |entries: &Value| entries[0]["content"]["text"] == "read /reviewers are missing";
    let shown = until(&client, &format!("{path}/transcript"), ended).await;
    assert_eq!(
        (&shown[3]["content"]["text"], &shown[3]["content"]["command"]),
        (&json!("/review it"), &json!(true))
    );
    assert_eq!(shown[1]["content"]["command"], false);
    assert_eq!(transcript(&client, &agent).await[3].1, "ran /review it");
}
