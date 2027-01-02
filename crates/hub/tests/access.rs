use crate::support::{hub, local_client, start};
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};

/// Everything else in the API's own description needs a token.
const OPEN: [&str; 3] = ["/v1/clients/pair", "/v1/health", "/v1/machines/pair"];
/// Both sides send files to each other. What each may read is decided per file.
const ALSO_FOR_MACHINES: [&str; 3] = ["/v1/files/{hash}", "/v1/uploads", "/v1/uploads/{hash}"];

#[tokio::test]
async fn every_endpoint_needs_a_token_unless_it_is_listed_here() {
    let home = hub().await;
    let nobody = Client::new(&home.hub.url, None);
    let wrong = Client::new(&home.hub.url, Some("huxflux_client_00".into()));
    let (_, machine) = home.client.pair_machine("laptop").await;
    let machine = Client::new(&home.hub.url, Some(machine));

    let api: Value = serde_json::from_str(&huxflux_hub::openapi().unwrap()).unwrap();
    let mut open = Vec::new();
    for (path, methods) in api["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            if operation["security"] == json!([{}]) {
                open.push(path.as_str());
                continue;
            }
            let method: Method = method.to_uppercase().parse().unwrap();
            let refused = |client: &'static str| format!("{method} {path} for {client}");
            let try_as = async |client: &Client| client.refused(method.clone(), path, &json!({})).await;
            assert_eq!(try_as(&nobody).await, (401, "token_missing".into()), "{}", refused("nobody"));
            assert_eq!(try_as(&wrong).await, (401, "unknown_client".into()), "{}", refused("a wrong token"));
            let is_refused = try_as(&machine).await == (401, "unknown_client".into());
            assert_eq!(is_refused, !ALSO_FOR_MACHINES.contains(&path.as_str()), "{}", refused("a machine"));
        }
    }
    assert_eq!(open, OPEN);
}

#[tokio::test]
async fn only_machines_connect_as_runners() {
    let home = hub().await;
    for client in [&home.client, &Client::new(&home.hub.url, None)] {
        assert_eq!(client.refused(Method::GET, "/v1/runner", &Value::Null).await.0, 401);
    }
}

#[tokio::test]
async fn a_client_is_paired_with_a_code_and_can_be_removed() {
    let home = hub().await;
    let code = home.client.post("/v1/pairing-codes", &json!({ "device": "client" })).await["code"].take();
    let nobody = Client::new(&home.hub.url, None);
    let request = json!({ "code": code, "name": "phone" });
    let paired = nobody.post("/v1/clients/pair", &request).await;
    let phone = Client::new(&home.hub.url, Some(paired["token"].as_str().unwrap().into()));
    let names: Vec<_> = phone
        .get("/v1/clients")
        .await
        .1
        .as_array()
        .unwrap()
        .iter()
        .map(|client| client["name"].clone())
        .collect();
    assert_eq!(names, ["This computer", "phone"]);

    let mut events = phone.follow("?topics=machine").await;
    let path = format!("/v1/clients/{}", paired["id"].as_str().unwrap());
    let (status, _) = home.client.send(Method::DELETE, &path, &Value::Null).await;
    assert_eq!(status.as_u16(), 204);
    assert_eq!(events.next().await, None, "its open stream ends too");
    assert_eq!(phone.refused(Method::GET, "/v1/agents", &Value::Null).await.0, 401);
}

#[tokio::test]
async fn guessing_codes_is_limited_for_machines_and_clients_together() {
    let home = hub().await;
    let nobody = Client::new(&home.hub.url, None);
    let guess = json!({ "code": "AAAA-AAAA", "name": "x" });
    for path in ["/v1/clients/pair", "/v1/machines/pair"].repeat(10) {
        assert_eq!(nobody.refused(Method::POST, path, &guess).await, (403, "invalid_code".into()));
    }
    for path in ["/v1/clients/pair", "/v1/machines/pair"] {
        assert_eq!(nobody.refused(Method::POST, path, &guess).await, (429, "too_many_attempts".into()));
    }
}

#[tokio::test]
async fn the_token_for_this_computer_is_private_kept_and_replaced_when_lost() {
    let home = hub().await;
    let file = huxflux_hub::local_token_file(home.folder.path());
    let first = tokio::fs::read_to_string(&file).await.unwrap();
    #[cfg(unix)]
    for (path, mode) in [(home.folder.path().join("local-token"), 0o600)] {
        let data = tokio::fs::metadata(path).await.unwrap();
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&data.permissions()) & 0o777, mode);
    }
    home.hub.end().await;

    let hub = start(home.folder.path().into()).await;
    let client = local_client(&hub, &home.folder).await;
    assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), first);
    client.get("/v1/clients").await;
    hub.end().await;

    tokio::fs::remove_file(&file).await.unwrap();
    let hub = start(home.folder.path().into()).await;
    let client = local_client(&hub, &home.folder).await;
    assert_ne!(tokio::fs::read_to_string(&file).await.unwrap(), first);
    client.get("/v1/clients").await;
}

#[tokio::test]
async fn a_program_on_this_computer_finds_the_hub_while_it_runs() {
    let home = hub().await;
    let file = huxflux_hub::address_file(home.folder.path());
    assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), home.hub.url);
    home.hub.end().await;
    assert!(!file.exists());

    let hub = start(home.folder.path().into()).await;
    local_client(&hub, &home.folder).await.get("/v1/clients").await;
    assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), hub.url);
}

#[tokio::test]
async fn two_hubs_cannot_share_a_folder() {
    let home = hub().await;
    let settings = huxflux_hub::Settings {
        home: home.folder.path().into(),
        listen: "127.0.0.1:0".parse().unwrap(),
        files: huxflux_hub::Limits::default(),
    };
    let error = huxflux_hub::Hub::open(settings).await.err().unwrap();
    assert!(format!("{error:#}").contains("another hub"), "{error:#}");
}
