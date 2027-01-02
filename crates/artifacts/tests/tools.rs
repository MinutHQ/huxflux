use std::sync::{Arc, Mutex};

use crate::support::{Maker, User, hub, load, maker, run};
use huxflux_agents::is_active;
use huxflux_artifacts::{ArtifactSettings, set_artifact_settings, tools};
use huxflux_kernel::{ProjectId, SpoolId, Token};
use huxflux_policy::Attempted;
use huxflux_protocol::{
    COLLECT_FILES, CollectFiles, CollectedFile, CollectedFiles, Failure, Hello, HubMessage, LiveAnswer,
    PROTOCOL_VERSION, RunnerMessage,
};
use huxflux_testkit::Hub;
use huxflux_tools::{Role, Tools, call_tool, prepare_call, save_token, set_role};
use serde_json::{Value, json};

/// A maker whose machine answers with whatever files the test has put there.
struct Player {
    maker: Maker,
    tools: Arc<Tools>,
    token: Token,
    files: Arc<Mutex<Result<CollectedFiles, &'static str>>>,
    asked: Arc<Mutex<Vec<CollectFiles>>>,
}

async fn player(hub: &Hub, project: Option<ProjectId>) -> Player {
    let maker = Maker { project, ..maker(hub).await };
    let token = Token::generate("agent").unwrap();
    let hash = token.hash();
    run(hub, move |tx| save_token(tx, maker.agent, &hash)).await.unwrap();
    if project.is_some() {
        run(hub, move |tx| set_role(tx, maker.agent, Role::Worker, project)).await.unwrap();
    }
    let tools = Arc::new(Tools::new(tools(&hub.live, &hub.files), is_active).unwrap());
    let files = Arc::new(Mutex::new(Ok::<_, &str>(CollectedFiles::default())));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (say, mut hear) = hub.open(maker.machine);
    let hello = Hello {
        protocol: PROTOCOL_VERSION,
        version: "test".into(),
        spool: SpoolId::generate(),
        newest_event: 0,
        capabilities: vec![],
        computer: None,
    };
    say.send(RunnerMessage::Hello(hello)).await.unwrap();
    assert!(matches!(hear.recv().await, Some(HubMessage::Welcome { .. })));
    let (answers, questions) = (files.clone(), asked.clone());
    tokio::spawn(async move {
        while let Some(message) = hear.recv().await {
            let HubMessage::Ask(question) = message else { continue };
            assert_eq!(question.kind, COLLECT_FILES);
            questions.lock().unwrap().push(serde_json::from_value(question.data).unwrap());
            let answer = match answers.lock().unwrap().clone() {
                Ok(files) => (serde_json::to_value(files).unwrap(), None),
                Err(code) => (Value::Null, Some(Failure { code: code.into(), message: "No.".into() })),
            };
            let answer = LiveAnswer { id: question.id, data: answer.0, failure: answer.1 };
            say.send(RunnerMessage::Answer(answer)).await.unwrap();
        }
    });
    Player { maker, tools, token, files, asked }
}

impl Player {
    async fn has(&self, hub: &Hub, files: &[(&str, &[u8])]) {
        let sent = self.maker.send(hub, files).await;
        let files = sent.into_iter().map(|file| CollectedFile { path: file.path, hash: file.hash }).collect();
        *self.files.lock().unwrap() = Ok(CollectedFiles { files });
    }

    async fn call(&self, hub: &Hub, name: &'static str, arguments: Value) -> Result<String, &'static str> {
        let token = self.token.reveal().to_owned();
        let prepared = prepare_call(&hub.store, &self.tools, &token, name, arguments).await;
        let arguments = prepared.map_err(|error| error.code())?;
        let tools = self.tools.clone();
        match run(hub, move |tx| call_tool(tx, &tools, &token, name, arguments)).await? {
            Attempted::Done(text) => Ok(text),
            Attempted::NotAllowed(decision) => panic!("{decision:?}"),
        }
    }

    async fn publish(&self, hub: &Hub, arguments: Value) -> Result<String, &'static str> {
        self.call(hub, "publish_artifact", arguments).await
    }

    async fn read(&self, hub: &Hub, arguments: Value) -> Result<String, &'static str> {
        self.call(hub, "read_artifact", arguments).await
    }
}

#[tokio::test]
async fn an_agent_publishes_reads_and_changes_an_artifact() {
    let hub = hub();
    let project = Some(ProjectId::generate());
    let (one, two) = (player(&hub, project).await, player(&hub, project).await);
    assert_eq!(one.read(&hub, json!({})).await.unwrap(), "There are no artifacts.");
    one.has(&hub, &[("out/index.html", b"<img src='a.png'><script src='https://x.example/a.js'>")]).await;
    let new = json!({ "files": ["out"], "title": "Sales", "text": "Sales per region" });
    assert_eq!(
        one.publish(&hub, new.clone()).await.unwrap(),
        "Published as artifact 1, version 1.\na.png isn't among the files.\nhttps://x.example/a.js won't load, \
         because pages have no network. Add it as a file."
    );
    {
        let asked = one.asked.lock().unwrap();
        assert_eq!((asked[0].paths.as_slice(), asked[0].max_files), (["out".to_owned()].as_slice(), 500));
        assert_eq!(asked[0].max_bytes, 50 * 1024 * 1024);
    }
    let again = one.publish(&hub, new).await.unwrap();
    assert!(again.starts_with("Artifact 1 is the same already, in version 1."), "{again}");

    assert_eq!(two.read(&hub, json!({})).await.unwrap(), "1 html: Sales (version 1)");
    assert_eq!(
        two.read(&hub, json!({ "artifact": 1 })).await.unwrap(),
        "1 html: Sales (version 1)\nVersion 1: Sales per region\n\nindex.html (54 bytes)"
    );
    two.has(&hub, &[("p.html", b"<b>new</b>")]).await;
    let change = json!({ "files": ["p.html"], "artifact": 1, "base": 1, "title": "Sales 2" });
    assert_eq!(two.publish(&hub, change).await.unwrap(), "Published as artifact 1, version 2.");
    let page = json!({ "artifact": 1, "path": "p.html" });
    assert_eq!(one.read(&hub, page).await.unwrap(), "<b>new</b>");
    let old = json!({ "artifact": 1, "version": 1, "path": "p.html" });
    assert_eq!(one.read(&hub, old).await, Err("file_missing"));
    assert_eq!(one.read(&hub, json!({ "artifact": 1, "version": 3 })).await, Err("version_not_found"));
    let up = json!({ "artifact": 1, "path": "../../hub.db" });
    assert_eq!(one.read(&hub, up).await, Err("file_missing"));
    assert_eq!(one.read(&hub, json!({})).await.unwrap(), "1 html: Sales 2 (version 2)");
}

#[tokio::test]
async fn nothing_is_sent_for_a_version_that_would_be_refused() {
    let hub = hub();
    let (one, stranger) = (player(&hub, None).await, player(&hub, None).await);
    let id = one.maker.page(&hub, "1").await.id;
    for number in 1..4 {
        one.maker.next(&hub, id, number, &format!("{number}+")).await.unwrap();
    }
    let new = json!({ "files": ["a"], "artifact": 1, "base": 1 });
    assert_eq!(stranger.publish(&hub, new.clone()).await, Err("artifact_not_found"));
    assert_eq!(stranger.read(&hub, json!({ "artifact": 1 })).await, Err("artifact_not_found"));
    assert_eq!(stranger.read(&hub, json!({})).await.unwrap(), "There are no artifacts.");
    assert_eq!(one.publish(&hub, new).await, Err("artifact_changed"));
    assert_eq!(one.publish(&hub, json!({ "files": ["a"] })).await, Err("invalid_artifact"));
    let kind = json!({ "files": ["a"], "title": "a", "text": "a", "kind": "simulator" });
    assert_eq!(one.publish(&hub, kind).await, Err("unknown_kind"));
    let chosen = json!({ "files": [{ "path": "a", "hash": "0" }], "title": "a", "text": "a" });
    assert_eq!(one.publish(&hub, chosen).await, Err("invalid_arguments"));
    let more = json!({ "files": ["a"], "title": "a", "text": "a", "agent": one.maker.agent });
    assert_eq!(one.publish(&hub, more).await, Err("invalid_arguments"));
    assert!(one.asked.lock().unwrap().is_empty() && stranger.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_failure_of_the_machine_saves_nothing() {
    let hub = hub();
    let one = player(&hub, None).await;
    let new = json!({ "files": ["a"], "title": "a", "text": "a" });
    *one.files.lock().unwrap() = Err("outside_workspace");
    assert_eq!(one.publish(&hub, new.clone()).await, Err("outside_workspace"));
    let foreign = player(&hub, None).await.maker.send(&hub, &[("a.md", b"a")]).await.remove(0);
    let claimed = CollectedFile { path: foreign.path, hash: foreign.hash };
    *one.files.lock().unwrap() = Ok(CollectedFiles { files: vec![claimed] });
    assert_eq!(one.publish(&hub, new.clone()).await, Err("file_not_found"), "another machine sent it");
    assert_eq!(one.read(&hub, json!({})).await.unwrap(), "There are no artifacts.");

    let token = one.token.reveal().to_owned();
    one.has(&hub, &[("a.md", b"a")]).await;
    let prepared = prepare_call(&hub.store, &one.tools, &token, "publish_artifact", new).await.unwrap();
    let off = ArtifactSettings { tools: false, max_mb: 50, hidden: vec![], name: String::new() };
    run(&hub, move |tx| set_artifact_settings(tx, User, &off)).await.unwrap();
    let tools = one.tools.clone();
    let late = run(&hub, move |tx| call_tool(tx, &tools, &token, "publish_artifact", prepared)).await;
    assert_eq!(late, Err("unknown_tool"), "turned off while the files came");
}

#[tokio::test]
async fn the_owner_can_continue_from_what_another_agent_made() {
    let hub = hub();
    let project = Some(ProjectId::generate());
    let (one, two) = (player(&hub, project).await, player(&hub, project).await);
    let id = one.maker.page(&hub, "1").await.id;
    two.has(&hub, &[("index.html", b"2")]).await;
    two.publish(&hub, json!({ "files": ["index.html"], "artifact": 1, "base": 1 })).await.unwrap();
    let versions = load(&hub, id).await.versions;
    assert_eq!((versions[0].made_by, versions[1].made_by), (Some(one.maker.agent), Some(two.maker.agent)));
}

#[tokio::test]
async fn the_machine_hears_which_hidden_files_the_user_allows() {
    let hub = hub();
    let player = player(&hub, None).await;
    player.has(&hub, &[("index.html", b"1")]).await;
    let new = json!({ "files": ["out"], "title": "a", "text": "a" });
    player.publish(&hub, new.clone()).await.unwrap();
    let hidden = vec![".well-known".to_owned()];
    let allow = ArtifactSettings { tools: true, max_mb: 50, hidden: hidden.clone(), name: String::new() };
    run(&hub, move |tx| set_artifact_settings(tx, User, &allow)).await.unwrap();
    player.publish(&hub, new).await.unwrap();
    let asked = player.asked.lock().unwrap();
    assert_eq!((&asked[0].hidden, &asked[1].hidden), (&vec![], &hidden));
}

#[tokio::test]
async fn an_agent_hears_how_its_page_saves_something_until_the_page_does() {
    let hub = hub();
    let one = player(&hub, None).await;
    one.has(&hub, &[("index.html", b"<b>1</b>")]).await;
    let new = json!({ "files": ["a"], "title": "Vote", "text": "a", "data": { "votes": { "onePerPerson": true } } });
    let told = one.publish(&hub, new.clone()).await.unwrap();
    assert!(told.contains("artifacts/start") && told.contains("artifacts/data/add"), "{told}");
    let shown = one.read(&hub, json!({ "artifact": 1 })).await.unwrap();
    assert!(shown.ends_with("index.html (8 bytes)\nsaves votes"), "{shown}");

    // Its next version keeps them, and the script can be in another file.
    one.has(&hub, &[("index.html", b"<b>2</b>"), ("a.js", b"call('artifacts/start')")]).await;
    let next = json!({ "files": ["a"], "artifact": 1, "base": 1 });
    assert_eq!(one.publish(&hub, next).await.unwrap(), "Published as artifact 1, version 2.");
    assert!(one.read(&hub, json!({ "artifact": 1 })).await.unwrap().ends_with("saves votes"));
    let without = json!({ "files": ["a"], "artifact": 1, "base": 2, "data": {} });
    one.publish(&hub, without).await.unwrap();
    assert!(!one.read(&hub, json!({ "artifact": 1 })).await.unwrap().contains("saves"));

    let mut wrong = new;
    for data in [json!({ "no/name": {} }), json!({ "votes": { "see": "nobody" } }), json!(["votes"])] {
        wrong["data"] = data;
        one.publish(&hub, wrong.clone()).await.unwrap_err();
    }
}
