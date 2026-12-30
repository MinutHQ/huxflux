//! A real browser that looks at what a worker with limits runs, with all the real programs. It has to be asked for by
//! name, because not every computer has a browser: `--run-ignored only -E 'test(/^browsers::/)'`.
#![cfg(target_os = "linux")]

use serde_json::{Value, json};

use crate::support::{Computer, agent, machine, say, transcript, until};

/// The worker's own address is the only one that a page finds on `localhost`.
const SCRIPT: &str = r#"shell mkdir site; echo '<title>Mine</title><button onclick="this.after(`Pressed`)">Press</button>' > site/index.html
shell (cd site && setsid python3 -m http.server 3000 >/dev/null 2>&1 &) ; until curl -s localhost:3000 >/dev/null; do sleep 0.05; done
shell hux browser open localhost:3000
shell hux browser click $(hux browser look | grep -o 'ref=e[0-9]*' | head -1 | cut -c5-)
shell hux browser look
shell file=$(hux browser screenshot | cut -d' ' -f3); head -c 4 $file | tail -c 3
shell hux browser open http://HUB/v1/health
shell hux browser look
shell ps -e | grep -c chrome
say the end"#;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a browser"]
async fn a_worker_tests_what_it_runs() {
    let computer = Computer::new().await;
    let _hub = computer.command(&["start"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    let client = computer.client().await;
    let machine = machine(&client).await;
    let access = json!({ "isolation": "restricted", "browser": true });
    client.post("/v1/access", &json!({ "scope": "default", "access": access })).await;
    let agent = agent(&client, &machine).await;
    say(&client, &agent, &SCRIPT.replace("HUB", &computer.address.to_string())).await;
    let done = |entries: &Value| {
        let text = entries[0]["content"]["text"].as_str().unwrap_or_default();
        entries[0]["kind"] == "text" && text.ends_with("the end")
    };
    until(&client, &format!("/v1/agents/{agent}/transcript"), done).await;
    let said = transcript(&client, &agent).await;
    let said: String = said.into_iter().skip(1).map(|(_, text)| text + "\n").collect();
    assert!(said.contains("Mine") && said.contains("Pressed"), "{said}");
    assert!(said.contains("PNG"), "a picture that the worker can read: {said}");
    assert!(said.contains("has no program that answers") && !said.contains("\"version\""), "{said}");
    assert!(said.contains("0\n[1]"), "the browser runs somewhere else: {said}");
}
