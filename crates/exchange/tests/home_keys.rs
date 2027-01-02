//! What the key of another system opens.

use std::convert::Infallible;

use futures_util::{StreamExt, stream};
use huxflux_access::{KeyContent, KeyReach, add_client, change_artifact_key, remove_artifact_key};
use huxflux_artifacts::{NO_PROJECT, remove_artifact};
use huxflux_commonartifacts::{Right, Rights};
use huxflux_files::{Who, save_file};
use huxflux_kernel::{ArtifactKeyId, FileHash, ProjectId};
use huxflux_policy::Caller::User;
use huxflux_projects::create_project;
use reqwest::{Body, Method, RequestBuilder};
use serde_json::{Value, json};

use crate::support::{Home, created, home, key, ok, refused, worker};

fn only(rights: &[Right]) -> Rights {
    rights.iter().copied().collect()
}

/// Another system, with less than everything.
struct System<'a> {
    home: &'a Home,
    id: ArtifactKeyId,
    token: String,
}

impl<'a> System<'a> {
    async fn new(home: &'a Home, reach: KeyReach, can: &[Right]) -> Self {
        let (id, token) = key(&home.hub, "Phone", reach, only(can)).await;
        Self { home, id, token }
    }

    fn ask(&self, method: Method, path: &str) -> RequestBuilder {
        let ask = self.home.plain(method, &format!("/common-artifacts/v1{path}")).bearer_auth(&self.token);
        ask.header("common-artifacts-for", "person")
    }

    async fn status(&self, method: Method, path: &str, content: &Value) -> u16 {
        let ask = self.ask(method, path).header("idempotency-key", "a").json(content);
        ask.send().await.unwrap().status().as_u16()
    }

    async fn listed(&self) -> Vec<String> {
        let page = ok(self.ask(Method::GET, "/artifacts")).await;
        assert_eq!(page.get("next"), None);
        let items = page["items"].as_array().unwrap();
        items.iter().map(|one| one["id"].as_str().unwrap().into()).collect()
    }

    async fn change(&self, reach: KeyReach, can: &[Right]) {
        let (id, new) = (self.id, KeyContent { name: "Phone".into(), reach, can: only(can) });
        self.home.hub.write(move |tx| change_artifact_key(tx, User, id, new)).await.unwrap();
    }
}

async fn project(home: &Home) -> ProjectId {
    let leader = json!({ "is": "agent", "agent": worker(&home.hub).await.agent });
    let new = json!({ "name": "Dark mode", "goal": "Everywhere", "leader": leader, "workers": 1 });
    let new = serde_json::from_value(new).unwrap();
    home.hub.write(move |tx| create_project(tx, User, new)).await.unwrap()
}

/// Its ID.
async fn push_into(home: &Home, space: &str, html: &str) -> String {
    let content = json!({ "space": space, "manifest": home.package(html, Value::Null).await });
    let ask = home.ask(Method::POST, "/artifacts").header("idempotency-key", html).json(&content);
    created(ask).await["id"].as_str().unwrap().into()
}

#[tokio::test]
async fn a_key_to_read_changes_nothing() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}", made["id"].as_str().unwrap());
    let comment = json!({ "version": made["current"], "text": "Hi" });
    let ask = home.ask(Method::POST, &format!("{path}/comments")).header("idempotency-key", "a");
    let comment_path =
        format!("{path}/comments/{}", created(ask.json(&comment)).await["id"].as_str().unwrap());
    let hash = FileHash::of(b"2").to_string();
    let next = json!({ "basedOn": made["current"], "manifest": home.package("2", Value::Null).await });

    let reader = System::new(&home, KeyReach::Everything, &[Right::Read]).await;
    let seen = ok(reader.ask(Method::GET, &path)).await;
    assert_eq!((&seen["access"]["can"], &seen["access"]["agents"]), (&json!(["read"]), &json!(["read"])));
    assert_eq!(ok(reader.ask(Method::GET, "/spaces")).await["items"][0]["canPush"], false);
    let version = format!("{path}/versions/{}", made["current"].as_str().unwrap());
    let new = json!({ "space": NO_PROJECT, "manifest": next["manifest"] });
    let missing = json!({ "sha256": [hash] });
    for (method, path, content) in [
        (Method::POST, "/artifacts", &new),
        (Method::POST, &format!("{path}/versions"), &next),
        (Method::POST, "/spaces/general/missing", &missing),
        (Method::PUT, &format!("/spaces/general/files/{hash}"), &Value::Null),
        (Method::POST, &format!("{path}/missing"), &missing),
        (Method::PUT, &format!("{path}/files/{hash}"), &Value::Null),
        (Method::POST, &format!("{path}/comments"), &comment),
        (Method::PATCH, &comment_path, &json!({ "text": "Ho" })),
        (Method::PATCH, &comment_path, &json!({ "resolved": true })),
        (Method::DELETE, &comment_path, &Value::Null),
        (Method::DELETE, &version, &Value::Null),
        (Method::DELETE, &path, &Value::Null),
    ] {
        assert_eq!(reader.status(method.clone(), path, content).await, 403, "{method} {path}");
    }
    let comments = home.get(&format!("{path}/comments")).await;
    assert_eq!(
        (&comments["items"][0]["text"], &comments["items"][0]["resolved"]),
        (&"Hi".into(), &false.into())
    );

    reader.change(KeyReach::Everything, &[Right::Read, Right::Comment]).await;
    assert_eq!(reader.status(Method::PATCH, &comment_path, &json!({ "text": "Ho" })).await, 200);
    assert_eq!(reader.status(Method::DELETE, &path, &Value::Null).await, 403);
}

#[tokio::test]
async fn what_is_out_of_reach_does_not_exist() {
    let home = home().await;
    let (mine, other) = (project(&home).await, project(&home).await);
    let inside = push_into(&home, &mine.to_string(), "inside").await;
    let outside = push_into(&home, &other.to_string(), "outside").await;
    let general = push_into(&home, NO_PROJECT, "general").await;
    let chosen = KeyReach::Artifacts { artifacts: [outside.parse().unwrap()].into() };
    let (of_project, of_one, empty) = (
        System::new(&home, KeyReach::Project { project: mine }, &Right::ALL).await,
        System::new(&home, chosen, &Right::ALL).await,
        System::new(&home, KeyReach::default(), &Right::ALL).await,
    );
    assert_eq!(of_project.listed().await, [inside.as_str()]);
    assert_eq!(of_one.listed().await, [outside.as_str()]);
    assert_eq!(empty.listed().await, Vec::<String>::new());

    let spaces = async |system: &System<'_>| ok(system.ask(Method::GET, "/spaces")).await["items"].clone();
    assert_eq!(spaces(&of_project).await, json!([{ "id": mine, "name": "Dark mode", "canPush": true }]));
    assert_eq!((spaces(&of_one).await, spaces(&empty).await), (json!([]), json!([])));
    let seen = ok(of_one.ask(Method::GET, &format!("/artifacts/{outside}"))).await;
    assert_eq!(seen.get("space"), None, "nor its project");

    let manifest = home.package("new", Value::Null).await;
    for (system, hidden, space) in
        [(&of_project, &outside, other.to_string()), (&of_project, &general, NO_PROJECT.into())]
            .into_iter()
            .chain([(&of_one, &inside, other.to_string()), (&empty, &general, NO_PROJECT.into())])
    {
        let not_found = (404, "not_found".to_owned());
        assert_eq!(refused(system.ask(Method::GET, &format!("/artifacts/{hidden}"))).await, not_found);
        assert_eq!(refused(system.ask(Method::DELETE, &format!("/artifacts/{hidden}"))).await, not_found);
        assert_eq!(refused(system.ask(Method::GET, &format!("/artifacts?space={space}"))).await, not_found);
        let new = json!({ "space": space, "manifest": manifest });
        let new = system.ask(Method::POST, "/artifacts").header("idempotency-key", "new").json(&new);
        assert_eq!(refused(new).await, not_found);
        let ask = system.ask(Method::POST, &format!("/spaces/{space}/missing"));
        assert_eq!(refused(ask.json(&json!({ "sha256": [] }))).await, not_found);
        let send = system.ask(Method::PUT, &format!("/spaces/{space}/files/{}", FileHash::of(b"a")));
        assert_eq!(refused(send.body("a")).await, not_found);
    }

    for id in [&inside, &outside] {
        let id = id.parse().unwrap();
        home.hub.write(move |tx| remove_artifact(tx, User, id)).await.unwrap();
    }
    let answer = async |system: &System<'_>, id: &str| {
        refused(system.ask(Method::GET, &format!("/artifacts/{id}"))).await.0
    };
    assert_eq!((answer(&of_project, &inside).await, answer(&of_project, &outside).await), (410, 404));
    assert_eq!((answer(&of_one, &outside).await, answer(&of_one, &inside).await), (410, 404));
}

#[tokio::test]
async fn it_never_hears_which_other_files_the_hub_has() {
    let home = home().await;
    let mine = project(&home).await;
    let files = home.hub.files.clone();
    let in_chat = home.hub.write(move |tx| save_file(tx, &files, b"secret", Who::User, "chat").map(drop));
    in_chat.await.unwrap();
    home.upload("from another system").await;
    push_into(&home, &mine.to_string(), "readable").await;

    let system = System::new(&home, KeyReach::Project { project: mine }, &Right::ALL).await;
    let hashes = ["secret", "from another system", "readable"].map(|text| FileHash::of(text.as_bytes()));
    let ask = system.ask(Method::POST, &format!("/spaces/{mine}/missing"));
    let missing = ok(ask.json(&json!({ "sha256": hashes }))).await;
    assert_eq!(missing["sha256"], json!(hashes[..2]));

    let file = json!({ "path": "index.html", "type": "text/html", "size": 6, "sha256": hashes[0] });
    let manifest = json!({
        "format": 1, "kind": "html", "title": "Page", "entry": "index.html", "text": "a", "files": [file],
    });
    let new = json!({ "space": mine, "manifest": manifest.to_string() });
    let push = async || {
        let ask = system.ask(Method::POST, "/artifacts").header("idempotency-key", "b").json(&new);
        ask.send().await.unwrap().status().as_u16()
    };
    assert_eq!(push().await, 409, "it would get the file by knowing its hash");
    ok(system.ask(Method::PUT, &format!("/spaces/{mine}/files/{}", hashes[0])).body("secret")).await;
    assert_eq!(push().await, 201);
}

#[tokio::test]
async fn taking_it_back_ends_what_is_open() {
    let home = home().await;
    let large = "a".repeat(40 << 20);
    let new = json!({ "space": NO_PROJECT, "manifest": home.package(&large, Value::Null).await });
    let made = created(home.ask(Method::POST, "/artifacts").header("idempotency-key", "a").json(&new)).await;
    let id = made["id"].as_str().unwrap();
    let system = System::new(&home, KeyReach::Everything, &Right::ALL).await;
    let path = format!("/artifacts/{id}/files/{}", FileHash::of(large.as_bytes()));
    let mut download = system.ask(Method::GET, &path).send().await.unwrap();
    assert_eq!(download.content_length(), Some(40 << 20));
    assert!(download.chunk().await.unwrap().is_some());

    // One that never gets to its end.
    let (first, seen) = tokio::sync::oneshot::channel();
    let parts = stream::once(async move {
        first.send(()).unwrap();
        Ok::<_, Infallible>("a")
    });
    let path = format!("/spaces/general/files/{}", FileHash::of(b"ab"));
    let upload = system.ask(Method::PUT, &path).header("content-length", 2);
    let upload = tokio::spawn(refused(upload.body(Body::wrap_stream(parts.chain(stream::pending())))));
    seen.await.unwrap();

    let key = system.id;
    home.hub.write(move |tx| remove_artifact_key(tx, User, key)).await.unwrap();
    assert_eq!(upload.await.unwrap(), (401, "not_signed_in".into()));
    let rest = async {
        while let Some(_piece) = download.chunk().await? {}
        Ok::<_, reqwest::Error>(())
    };
    assert!(rest.await.is_err(), "nobody takes a part of a file for all of it");
    assert_eq!(refused(system.ask(Method::GET, "/me")).await, (401, "not_signed_in".into()));
}

#[tokio::test]
async fn an_app_of_this_hub_still_gets_in_as_an_app() {
    let home = home().await;
    let project = project(&home).await;
    push_into(&home, &project.to_string(), "1").await;
    let (_, token) = home.hub.write(|tx| add_client(tx, User, "Laptop")).await.unwrap();
    let ask = home.plain(Method::GET, "/common-artifacts/v1/artifacts").bearer_auth(&token);
    let seen = ok(ask.header("common-artifacts-for", "person")).await;
    assert_eq!(seen["items"][0]["access"]["can"], json!(["read", "use", "comment", "write"]));
}
