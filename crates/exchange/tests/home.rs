use huxflux_artifacts::allow_agents;
use huxflux_commonartifacts::{Right, sha256};
use huxflux_kernel::FileHash;
use huxflux_policy::Caller::User;
use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{created, header, home, ok, problem, refused};

#[tokio::test]
async fn everyone_learns_what_it_can_and_nothing_else() {
    let home = home().await;
    let about = ok(home.plain(Method::GET, "/.well-known/common-artifacts")).await;
    assert_eq!((&about["versions"], &about["features"]), (&json!([1]), &json!(["push", "comments"])));
    let api = about["api"].as_str().unwrap().to_owned();
    for path in ["/me", "/spaces", "/artifacts"] {
        let request = home.plain(Method::GET, &format!("{api}{path}"));
        assert_eq!(refused(request).await, (401, "not_signed_in".into()), "{path}");
    }
    let wrong = home.plain(Method::GET, &format!("{api}/me")).bearer_auth("nobody");
    assert_eq!(refused(wrong).await.0, 401);
    assert_eq!(home.get("/me").await["id"], "user");
    assert_eq!(home.get("/spaces").await["items"][0]["id"], "general");
    assert_eq!(refused(home.ask(Method::GET, "/other")).await, (404, "not_found".into()));
    let wrong = home.ask(Method::GET, "/artifacts?space=other");
    assert_eq!(refused(wrong).await, (404, "not_found".into()));
}

#[tokio::test]
async fn an_artifact_is_pushed_and_read_back_exactly() {
    let home = home().await;
    let html = "<b>1</b>";
    let hash = FileHash::of(html.as_bytes()).to_string();
    let ask = json!({ "sha256": [hash] });
    let missing = ok(home.ask(Method::POST, "/spaces/general/missing").json(&ask)).await;
    assert_eq!(missing["sha256"], json!([hash]));
    let bad = home.ask(Method::PUT, &format!("/spaces/general/files/{hash}")).body("other");
    assert_eq!(refused(bad).await, (400, "invalid".into()), "another content than its name says");

    let made = home.push(html, Value::Null).await;
    let id = made["id"].as_str().unwrap();
    let missing = ok(home.ask(Method::POST, "/spaces/general/missing").json(&ask)).await;
    assert_eq!(missing["sha256"], json!([]));
    assert_eq!(home.push(html, Value::Null).await["id"], made["id"], "the same key");
    let current = made["current"].as_str().unwrap();
    let request = home.ask(Method::GET, &format!("/artifacts/{id}/versions/{current}"));
    let manifest = request.send().await.unwrap();
    assert_eq!(header(&manifest, "content-disposition"), "attachment");
    let manifest = manifest.text().await.unwrap();
    assert_eq!(sha256(manifest.as_bytes()), current);

    let file = home.ask(Method::GET, &format!("/artifacts/{id}/files/{hash}")).send().await.unwrap();
    assert_eq!(header(&file, "content-type"), "application/octet-stream");
    assert_eq!(header(&file, "content-disposition"), "attachment");
    assert_eq!(header(&file, "x-content-type-options"), "nosniff");
    assert_eq!(file.text().await.unwrap(), html);
    let part = home.ask(Method::GET, &format!("/artifacts/{id}/files/{hash}")).header("range", "bytes=0-2");
    assert_eq!(part.send().await.unwrap().text().await.unwrap(), "<b>");
    let other = home.upload("not in it").await;
    let wrong = home.ask(Method::GET, &format!("/artifacts/{id}/files/{other}"));
    assert_eq!(refused(wrong).await.0, 404);
}

#[tokio::test]
async fn whoever_was_slower_hears_what_is_there_now() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}/versions", made["id"].as_str().unwrap());
    let next = async |html, based_on: &Value| {
        let content = json!({ "basedOn": based_on, "manifest": home.package(html, Value::Null).await });
        home.agent_uploads(html).await;
        home.agent(Method::POST, &path).json(&content)
    };
    let second = created(next("2", &made["current"]).await).await;
    assert_eq!(second["updatedBy"]["agent"], json!({ "name": "Report", "system": "Laptop" }));
    let (status, conflict) = problem(next("3", &made["current"]).await).await;
    assert_eq!((status, &conflict["code"]), (409, &json!("conflict")));
    assert_eq!((&conflict["current"], &conflict["updatedBy"]), (&second["current"], &second["updatedBy"]));

    let unsent =
        home.package("4", Value::Null).await.replace(&FileHash::of(b"4").to_string(), &"a".repeat(64));
    let content = json!({ "basedOn": second["current"], "manifest": unsent });
    let (_, missing) = problem(home.ask(Method::POST, &path).json(&content)).await;
    assert_eq!((&missing["code"], &missing["sha256"]), (&json!("missing_files"), &json!(["a".repeat(64)])));

    let same = json!({ "basedOn": null, "manifest": home.package("2", Value::Null).await });
    let same = home.ask(Method::POST, &path).json(&same).send().await.unwrap();
    assert_eq!(same.status().as_u16(), 200, "nothing was added");

    let old = format!("{path}/{}", made["current"].as_str().unwrap());
    ok(home.ask(Method::DELETE, &old)).await;
    assert_eq!(refused(home.ask(Method::GET, &old)).await, (410, "gone".into()));
    assert_eq!(home.get(&path).await["items"][1]["deleted"], true);
    assert_eq!(refused(next("1", &second["current"]).await).await, (410, "gone".into()));
}

#[tokio::test]
async fn losing_access_changes_the_mark_of_an_unchanged_artifact() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}", made["id"].as_str().unwrap());
    let mark = header(&home.ask(Method::GET, &path).send().await.unwrap(), "etag");
    let again = async || {
        let request = home.ask(Method::GET, &path).header("if-none-match", &mark);
        request.send().await.unwrap().status().as_u16()
    };
    assert_eq!(again().await, 304);
    ok(home.agent(Method::GET, &path)).await;
    let id = made["id"].as_str().unwrap().parse().unwrap();
    let read = [Right::Read].into_iter().collect();
    home.hub.write(move |tx| allow_agents(tx, User, id, &read)).await.unwrap();
    assert_eq!(again().await, 200);
    assert_eq!(refused(home.agent(Method::DELETE, &path)).await, (403, "not_allowed".into()));
    home.hub.write(move |tx| allow_agents(tx, User, id, &[].into_iter().collect())).await.unwrap();
    assert_eq!(refused(home.agent(Method::GET, &path)).await, (404, "not_found".into()));
    let unmarked = home.plain(Method::GET, &format!("/common-artifacts/v1{path}")).bearer_auth(&home.token);
    assert_eq!(refused(unmarked).await.0, 404, "whoever doesn't say so counts as an agent");
    ok(home.ask(Method::DELETE, &path)).await;
    ok(home.ask(Method::DELETE, &path)).await;
    assert_eq!(refused(home.ask(Method::GET, &path)).await, (410, "gone".into()));
    assert_eq!(refused(home.agent(Method::GET, &path)).await.0, 404, "an agent never knew of it");
}

#[tokio::test]
async fn an_editor_of_one_artifact_sends_files_without_its_space() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}", made["id"].as_str().unwrap());
    let hash = FileHash::of(b"new").to_string();
    let ask = || home.agent(Method::POST, &format!("{path}/missing")).json(&json!({ "sha256": [hash] }));
    let send = || home.agent(Method::PUT, &format!("{path}/files/{hash}")).body("new");
    assert_eq!(ok(ask()).await["sha256"], json!([hash]));
    assert_eq!(send().send().await.unwrap().status().as_u16(), 204);
    assert_eq!(ok(ask()).await["sha256"], json!([]));

    let id = made["id"].as_str().unwrap().parse().unwrap();
    let read = [Right::Read].into_iter().collect();
    home.hub.write(move |tx| allow_agents(tx, User, id, &read)).await.unwrap();
    assert_eq!(refused(ask()).await, (403, "not_allowed".into()));
    assert_eq!(refused(send()).await, (403, "not_allowed".into()));
    home.hub.write(move |tx| allow_agents(tx, User, id, &[].into_iter().collect())).await.unwrap();
    assert_eq!(refused(ask()).await, (404, "not_found".into()));
    assert_eq!(refused(send()).await, (404, "not_found".into()));
}

#[tokio::test]
async fn an_agent_hears_of_a_deletion_only_if_an_agent_was_involved() {
    let home = home().await;
    for (html, by_agent, expected) in [("1", false, 404), ("2", true, 410)] {
        let made = home.push(html, Value::Null).await;
        let path = format!("/artifacts/{}", made["id"].as_str().unwrap());
        let delete =
            if by_agent { home.agent(Method::DELETE, &path) } else { home.ask(Method::DELETE, &path) };
        ok(delete).await;
        assert_eq!(refused(home.agent(Method::GET, &path)).await.0, expected);
        assert_eq!(refused(home.ask(Method::GET, &path)).await.0, 410);
    }
    let made = json!({ "space": "general", "manifest": home.package("3", Value::Null).await });
    home.agent_uploads("3").await;
    let made =
        created(home.agent(Method::POST, "/artifacts").header("idempotency-key", "3").json(&made)).await;
    let path = format!("/artifacts/{}", made["id"].as_str().unwrap());
    ok(home.ask(Method::DELETE, &path)).await;
    assert_eq!(refused(home.agent(Method::GET, &path)).await.0, 410, "it made this one");
}

#[tokio::test]
async fn a_wrong_method_is_a_place_that_does_not_exist() {
    let home = home().await;
    assert_eq!(refused(home.ask(Method::DELETE, "/me")).await, (404, "not_found".into()));
    for path in ["/me", "/nothing"] {
        let request = home.plain(Method::DELETE, &format!("/common-artifacts/v1{path}"));
        assert_eq!(refused(request).await.0, 401, "{path}: not told without signing in");
    }
}

#[tokio::test]
async fn what_can_not_be_a_file_is_wrong_wherever_it_is_asked_for() {
    let home = home().await;
    let made = home.push("1", Value::Null).await;
    let path = format!("/artifacts/{}/files/unknown", made["id"].as_str().unwrap());
    assert_eq!(refused(home.ask(Method::GET, &path)).await, (400, "invalid".into()));
}

#[tokio::test]
async fn it_keeps_what_a_page_would_save_in_its_manifest_but_offers_no_data() {
    let home = home().await;
    let made = home.push("1", json!({ "votes": {} })).await;
    let path = format!("/artifacts/{}/data/votes", made["id"].as_str().unwrap());
    assert_eq!(refused(home.ask(Method::GET, &path)).await, (404, "not_found".into()));
    let add = home.ask(Method::POST, &path).header("idempotency-key", "a").json(&json!({ "value": 1 }));
    assert_eq!(refused(add).await, (404, "not_found".into()));
}
