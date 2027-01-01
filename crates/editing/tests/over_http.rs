use axum::Extension;
use huxflux_access::{add_client, remove_client, require_client};
use huxflux_editing::routes;
use huxflux_policy::Caller::User;
use huxflux_testkit::{Client, Events};
use huxflux_web::Web;
use loro::{LoroDoc, VersionVector};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::support::{Desk, bytes};

/// Returns the address of the document, a client, and what removes it.
async fn serve(desk: &Desk, names: [&'static str; 2]) -> (String, [(Client, huxflux_kernel::ClientId); 2]) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let web = Web::new(desk.hub.store.clone());
    let signed_in = axum::middleware::from_fn_with_state(web.clone(), require_client);
    let app = routes().split_for_parts().0.route_layer(signed_in);
    let app = app.layer(Extension(desk.editing.clone())).with_state(web);
    tokio::spawn(async move { axum::serve(listener, app).await });
    let client = async |name| {
        let (id, token) = desk.hub.write(move |tx| add_client(tx, User, name)).await.unwrap();
        (Client::new(&url, Some(token)), id)
    };
    let clients = [client(names[0]).await, client(names[1]).await];
    (format!("/v1/artifacts/{}/editing", desk.plan), clients)
}

async fn opened(events: &mut Events) -> (Value, LoroDoc) {
    let frame = events.next().await.unwrap();
    assert_eq!(frame.kind, "open");
    let doc = LoroDoc::new();
    doc.import(&bytes(frame.data["changes"].as_str().unwrap())).unwrap();
    doc.set_peer_id(frame.data["editor"].as_str().unwrap().parse().unwrap()).unwrap();
    (frame.data, doc)
}

fn sent(opened: &Value, more: &Value) -> Value {
    let mut body = json!({ "document": opened["document"], "editor": opened["editor"] });
    body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    body
}

#[tokio::test]
async fn two_apps_edit_over_http_until_the_user_removes_one() {
    let desk = Desk::new().await;
    let (path, [(laptop, _), (phone, phone_id)]) = serve(&desk, ["Laptop", "Phone"]).await;
    let mut on_laptop = laptop.follow_at(&path).await;
    let (first, doc) = opened(&mut on_laptop).await;
    assert_eq!((&first["kind"], &first["version"]), (&json!("markdown"), &json!(1)));
    let mut on_phone = phone.follow_at(&path).await;
    let (second, other) = opened(&mut on_phone).await;
    assert_eq!(second["people"][0]["device"], "Laptop");
    let alone = on_laptop.next().await.unwrap();
    assert_eq!((alone.kind.as_str(), &alone.data), ("news", &json!({ "type": "people", "people": [] })));
    assert_eq!(on_laptop.next().await.unwrap().data["people"][0]["device"], "Phone");
    assert_eq!(on_phone.next().await.unwrap().data["people"][0]["device"], "Laptop");

    let known = VersionVector::decode(&bytes(first["known"].as_str().unwrap())).unwrap();
    doc.get_text("text").insert(0, "Our ").unwrap();
    doc.commit();
    let changes = doc.export_json_updates_without_peer_compression(&known, &doc.oplog_vv()).unwrap();
    let changes = json!({ "changes": serde_json::to_string(&changes).unwrap() });
    let post = async |client: &Client, to: &str, body: Value| {
        client.send(Method::POST, &format!("{path}/{to}"), &body).await.0.as_u16()
    };
    let as_laptop = sent(&first, &changes);
    let refusal = phone.refused(Method::POST, &format!("{path}/changes"), &as_laptop).await;
    assert_eq!(refusal, (409, "not_open".into()), "only the app that has this editor can use it");
    assert_eq!(post(&laptop, "changes", as_laptop).await, 204);
    let heard = on_phone.next().await.unwrap();
    other.import(&bytes(heard.data["changes"].as_str().unwrap())).unwrap();
    assert!(other.get_text("text").to_string().starts_with("Our # Plan"));
    assert_eq!(post(&phone, "cursor", sent(&second, &json!({ "cursor": "here" }))).await, 204);
    let cursor = json!({ "type": "cursor", "editor": second["editor"], "cursor": "here" });
    assert_eq!(on_laptop.next().await.unwrap().data, cursor);

    desk.hub.write(move |tx| remove_client(tx, User, phone_id)).await.unwrap();
    while let Some(frame) = on_phone.next().await {
        assert_eq!(frame.kind, "news");
    }
    assert_eq!(on_laptop.next().await.unwrap().data["people"], json!([]));
    assert_eq!(post(&phone, "cursor", sent(&second, &json!({}))).await, 401);
}

#[tokio::test]
async fn wrong_requests_are_refused() {
    let desk = Desk::new().await;
    let (path, [(client, _), _]) = serve(&desk, ["Laptop", "Phone"]).await;
    let get = async |query: &str| client.refused(Method::GET, &format!("{path}{query}"), &Value::Null).await;
    assert_eq!(get("?editor=me").await, (400, "invalid_id".into()));
    assert_eq!(get("?has=%25").await, (400, "unknown_version".into()));
    let missing = "/v1/artifacts/art_00000000000000000000000000000000/editing";
    assert_eq!(client.refused(Method::GET, missing, &Value::Null).await, (404, "artifact_not_found".into()));
    let nobody = Client::new(client.url(), None);
    assert_eq!(nobody.refused(Method::GET, &path, &Value::Null).await.0, 401);
    let mut events = client.follow_at(&path).await;
    let (open, _) = opened(&mut events).await;
    let body = sent(&open, &json!({ "changes": "{}" }));
    let refusal = client.refused(Method::POST, &format!("{path}/changes"), &body).await;
    assert_eq!(refusal, (400, "broken_change".into()));
}
