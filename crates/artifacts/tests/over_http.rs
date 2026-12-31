use huxflux_kernel::FileHash;
use reqwest::Method;
use serde_json::{Value, json};

use crate::{support::maker, views::serve};

#[tokio::test]
async fn a_client_finds_comments_and_deletes_artifacts() {
    let server = serve().await;
    let (client, maker) = (&server.client, maker(&server.hub).await);
    let first = maker.page(&server.hub, "1").await;
    maker.next(&server.hub, first.id, 1, "2").await.unwrap();
    let second = maker.page(&server.hub, "3").await;
    let (_, all) = client.get("/v1/artifacts").await;
    assert_eq!((all[0]["id"].as_str(), all.as_array().unwrap().len()), (Some(&*second.id.to_string()), 2));
    assert_eq!(client.get("/v1/artifacts?before=2&limit=1").await.1[0]["number"], 1);
    let own = client.get(&format!("/v1/artifacts?agent={}", maker.agent)).await.1;
    assert_eq!(own.as_array().unwrap().len(), 2);
    let other = "prj_00000000000000000000000000000001";
    assert_eq!(client.get(&format!("/v1/artifacts?project={other}")).await.1, json!([]));

    let path = format!("/v1/artifacts/{}", first.id);
    let request = client.request(Method::GET, &format!("{path}/versions/1")).send().await.unwrap();
    let manifest = request.text().await.unwrap();
    let (_, details) = client.get(&path).await;
    assert_eq!(details["versions"][0]["hash"], FileHash::of(manifest.as_bytes()).to_string());
    for (wrong, status, code) in [
        (format!("{path}/versions/3"), 404, "version_not_found"),
        (format!("{path}/versions/x"), 404, "version_not_found"),
        ("/v1/artifacts/7/versions/1".into(), 400, "invalid_id"),
        ("/v1/artifacts/art_00000000000000000000000000000000".into(), 404, "artifact_not_found"),
    ] {
        assert_eq!(client.refused(Method::GET, &wrong, &Value::Null).await, (status, code.into()), "{wrong}");
    }

    let place = json!({ "type": "area", "x": 0.1, "y": 0.1, "width": 0.5, "height": 0.5 });
    let comment = json!({ "version": 2, "text": "Too red", "place": place });
    let made = client.post(&format!("{path}/comments"), &comment).await["id"].take();
    assert_eq!(client.get(&path).await.1["comments"][0]["place"]["x"], 0.1);
    let one = format!("/v1/artifact-comments/{}", made.as_str().unwrap());
    assert_eq!(client.send(Method::DELETE, &one, &Value::Null).await.0.as_u16(), 204);
    client.post(&format!("{path}/comments"), &comment).await;
    assert!(client.post(&format!("{path}/comments/send"), &Value::Null).await["id"].is_string());
    assert_eq!(client.send(Method::DELETE, &path, &Value::Null).await.0.as_u16(), 204);
    assert_eq!(client.refused(Method::GET, &path, &Value::Null).await.0, 404);

    let (_, kinds) = client.send(Method::GET, "/v1/kinds", &Value::Null).await;
    assert_eq!((&kinds[0]["id"], &kinds[0]["shown"]), (&json!("html"), &json!("in_frame")));
    client.post("/v1/artifact-settings", &json!({ "tools": false, "max_mb": 9 })).await;
    assert_eq!(
        client.get("/v1/artifact-settings").await.1,
        json!({ "tools": false, "max_mb": 9, "hidden": [], "name": "" })
    );
}
