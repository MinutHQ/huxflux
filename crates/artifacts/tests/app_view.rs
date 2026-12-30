use std::collections::HashSet;

use huxflux_artifacts::NewVersion;
use huxflux_kernel::ArtifactId;
use huxflux_testkit::Client;
use reqwest::Method;
use serde_json::{Value, json};

use crate::{
    support::{maker, titled},
    views::{Server, header, serve},
};

async fn page(server: &Server, id: ArtifactId, more: &str) -> Value {
    let (status, page) =
        server.client.send(Method::GET, &format!("/v1/artifacts/{id}/page?{more}"), &Value::Null).await;
    assert_eq!(status.as_u16(), 200, "{page}");
    page
}

#[tokio::test]
async fn an_app_gets_the_same_rules_as_a_browser() {
    let server = serve().await;
    let maker = maker(&server.hub).await;
    let files = maker.send(&server.hub, &[("p/my page.html", b"<b>1</b>"), ("p/a/app.js", b"1")]).await;
    let made = maker.publish(&server.hub, NewVersion { files, ..titled("Sales") }).await.unwrap();
    let path = server.open(made.id).await;
    let host = server.url.strip_prefix("http://").unwrap();

    for (scheme, start) in [("own", "huxflux-artifact://"), ("https", "https://huxflux-artifact.")] {
        let page = page(&server, made.id, &format!("scheme={scheme}")).await;
        let (address, folder) = (page["address"].as_str().unwrap(), page["folder"].as_str().unwrap());
        assert!(address.starts_with(start) && folder == format!("{address}c/"), "{page}");
        let check = async |path: &str, headers: &Value| {
            let shown = server.load(path).await;
            let headers = headers.as_object().unwrap();
            assert!(headers.len() >= 7, "{headers:?}");
            for (name, value) in headers {
                let as_shown = header(&shown, name).replace(&format!("{host}{}c/", self::path(path)), folder);
                assert_eq!(value, &json!(as_shown), "{name}");
            }
            for name in ["content-security-policy", "connection-allowlist", "permissions-policy"] {
                assert_eq!(headers.contains_key(name), shown.headers().contains_key(name), "{name}");
            }
            shown
        };
        let outer = check(&path, &page["headers"]).await;
        assert_eq!(page["html"], outer.text().await.unwrap());
        let files = page["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        for file in files {
            let name = file["path"].as_str().unwrap().replace(' ', "%20");
            let shown = check(&format!("{path}c/{name}"), &page["file_headers"]).await;
            assert_eq!(file["content_type"], header(&shown, "content-type"));
            assert_eq!(file["size"], shown.content_length().unwrap());
        }
    }
}

/// `/view/{secret}/` of anything behind it.
fn path(of: &str) -> String {
    of.split_inclusive('/').take(3).collect()
}

#[tokio::test]
async fn no_two_pages_have_the_same_address() {
    let server = serve().await;
    let made = maker(&server.hub).await.page(&server.hub, "one").await;
    let mut known = HashSet::new();
    for scheme in ["own", "https", "own", "https"] {
        let page = page(&server, made.id, &format!("scheme={scheme}")).await;
        let address = page["address"].as_str().unwrap().to_owned();
        let name = address.split(['.', '/']).find(|part| part.len() == 32).unwrap().to_owned();
        assert_eq!(
            scheme == "https",
            address.ends_with(".invalid/"),
            "no server may ever have it: {address}"
        );
        assert!(known.insert(name), "{address}");
    }
}

#[tokio::test]
async fn an_app_gets_only_pages_and_only_with_a_token() {
    let server = serve().await;
    let maker = maker(&server.hub).await;
    let made = maker.page(&server.hub, "one").await;
    maker.next(&server.hub, made.id, 1, "two").await.unwrap();
    let old = page(&server, made.id, "scheme=own&version=1").await;
    assert_eq!((&old["version"], &old["files"][0]["size"]), (&json!(1), &json!(3)));
    assert_eq!(page(&server, made.id, "scheme=own").await["version"], 2);

    let refused = async |client: &Client, id: ArtifactId, more: &str| {
        client.refused(Method::GET, &format!("/v1/artifacts/{id}/page?{more}"), &Value::Null).await
    };
    let nobody = Client::new(&server.url, None);
    assert_eq!(refused(&nobody, made.id, "scheme=own").await, (401, "token_missing".into()));
    let missing = refused(&server.client, made.id, "scheme=own&version=3").await;
    assert_eq!(missing, (404, "version_not_found".into()));
    let unknown = refused(&server.client, ArtifactId::generate(), "scheme=own").await;
    assert_eq!(unknown, (404, "artifact_not_found".into()));
    for wrong in ["", "scheme=http", "scheme=https://evil.example"] {
        assert_eq!(refused(&server.client, made.id, wrong).await.0, 400, "{wrong}");
    }
    let files = maker.send(&server.hub, &[("a.md", b"<script>")]).await;
    let text = maker.publish(&server.hub, NewVersion { files, ..titled("a") }).await.unwrap();
    assert_eq!(refused(&server.client, text.id, "scheme=own").await, (409, "not_a_page".into()));
}
