use std::time::Duration;

use axum::Extension;
use huxflux_access::{clients, require_client};
use huxflux_artifacts::{NewVersion, Views, remove_artifact, routes, view_routes};
use huxflux_kernel::ArtifactId;
use huxflux_testkit::{Client, Hub};
use huxflux_web::Web;
use reqwest::{Method, Response};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::support::{User, hub, maker, run, titled};

pub(crate) struct Server {
    pub(crate) hub: Hub,
    pub(crate) url: String,
    pub(crate) client: Client,
}

/// The endpoints as the hub offers them, and a client that may use them.
pub(crate) async fn serve() -> Server {
    let hub = hub();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let web = Web::new(hub.store.clone());
    let app = routes()
        .split_for_parts()
        .0
        .route_layer(axum::middleware::from_fn_with_state(web.clone(), require_client))
        .merge(view_routes())
        .layer(Extension(Views::default()))
        .layer(Extension(hub.files.clone()))
        .with_state(web);
    tokio::spawn(async move { axum::serve(listener, app).await });
    let (_, token) = run(&hub, |tx| huxflux_access::add_client(tx, User, "app")).await.unwrap();
    let client = Client::new(&url, Some(token));
    Server { hub, url, client }
}

impl Server {
    pub(crate) async fn open(&self, id: ArtifactId) -> String {
        let answer = self.client.post(&format!("/v1/artifacts/{id}/view"), &json!({})).await;
        answer["path"].as_str().unwrap().to_owned()
    }

    /// As a browser does, without any token.
    pub(crate) async fn load(&self, path: &str) -> Response {
        let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(10)).build().unwrap();
        http.get(format!("{}{path}", self.url)).send().await.unwrap()
    }
}

pub(crate) fn header(response: &Response, name: &str) -> String {
    response.headers().get(name).map(|value| value.to_str().unwrap().to_owned()).unwrap_or_default()
}

#[tokio::test]
async fn a_page_is_served_with_limits_that_name_only_its_own_folder() {
    let server = serve().await;
    let maker = maker(&server.hub).await;
    let sent: [(&str, &[u8]); 4] =
        [("p/my page.html", b"<b>1</b>"), ("p/a/app.js", b"1"), ("p/x.svg", b"<svg/>"), ("p/no.png", b"<b>")];
    let files = maker.send(&server.hub, &sent).await;
    let page = maker.publish(&server.hub, NewVersion { files, ..titled("Sales") }).await.unwrap();
    let path = server.open(page.id).await;
    let outer = server.load(&path).await;
    let own = format!("{}{path}c/", server.url.strip_prefix("http://").unwrap());
    let policy = header(&outer, "content-security-policy");
    assert!(policy.starts_with("default-src 'none'"), "{policy}");
    assert!(policy.contains(&format!("frame-src {own};")) && policy.ends_with("sandbox allow-scripts"));
    assert_eq!(header(&outer, "connection-allowlist"), "", "some versions of Chrome crash with it");
    assert!(outer.text().await.unwrap().contains("src=\"c/my%20page.html\""));

    for (name, media_type) in [
        ("my%20page.html", "text/html; charset=utf-8"),
        ("a/app.js", "text/javascript; charset=utf-8"),
        ("x.svg", "image/svg+xml; charset=utf-8"),
        ("no.png", "application/octet-stream"),
    ] {
        let file = server.load(&format!("{path}c/{name}")).await;
        assert_eq!(
            (file.status().as_u16(), header(&file, "content-type")),
            (200, media_type.into()),
            "{name}"
        );
        let policy = header(&file, "content-security-policy");
        assert!(policy.starts_with("default-src 'none';") && policy.ends_with("sandbox allow-scripts"));
        assert!(!policy.contains("'self'") && !policy.contains('*') && !policy.contains("allow-same-origin"));
        let hosts: Vec<_> = policy.split([' ', ';']).filter(|part| part.contains('/')).collect();
        assert!(!hosts.is_empty() && hosts.iter().all(|host| *host == own), "{policy}");
        assert_eq!(header(&file, "connection-allowlist"), "(response-origin)");
        assert_eq!(header(&file, "x-content-type-options"), "nosniff");
        assert_eq!(header(&file, "referrer-policy"), "no-referrer");
        assert_eq!(header(&file, "set-cookie"), "");
    }
}

#[tokio::test]
async fn an_address_opens_one_artifact_and_no_other_file() {
    let server = serve().await;
    let maker = maker(&server.hub).await;
    let (one, two) = (maker.page(&server.hub, "one").await, maker.page(&server.hub, "two").await);
    let path = server.open(one.id).await;
    assert_eq!(server.load(&format!("{path}c/index.html")).await.text().await.unwrap(), "one");
    for wrong in [
        "c/other.html",
        "c/..%2f..%2f..%2fhub.db",
        "c/%2fetc%2fpasswd",
        "c/index.html%00",
        "c//index.html",
        "c/",
        "x",
    ] {
        assert_eq!(server.load(&format!("{path}{wrong}")).await.status().as_u16(), 404, "{wrong}");
    }
    assert_eq!(server.load("/view/huxflux_view_00/").await.status().as_u16(), 404);
    let hidden = server.load(&format!("/view/{}/", two.id)).await;
    assert_eq!(hidden.status().as_u16(), 404);

    maker.next(&server.hub, one.id, 1, "changed").await.unwrap();
    let same = server.load(&format!("{path}c/index.html")).await.text().await.unwrap();
    assert_eq!(same, "one", "it stays with its version");
}

#[tokio::test]
async fn an_address_ends_with_its_client_and_with_the_artifact() {
    let server = serve().await;
    let page = maker(&server.hub).await.page(&server.hub, "one").await;
    let path = server.open(page.id).await;
    assert_eq!(server.load(&path).await.status().as_u16(), 200);
    let id = server.hub.read(clients).await[0].id;
    run(&server.hub, move |tx| huxflux_access::remove_client(tx, User, id)).await.unwrap();
    for part in ["", "c/index.html"] {
        assert_eq!(server.load(&format!("{path}{part}")).await.status().as_u16(), 404);
    }

    let server = serve().await;
    let page = maker(&server.hub).await.page(&server.hub, "one").await;
    let path = server.open(page.id).await;
    run(&server.hub, move |tx| remove_artifact(tx, User, page.id)).await.unwrap();
    for part in ["", "c/index.html"] {
        assert_eq!(server.load(&format!("{path}{part}")).await.status().as_u16(), 404);
    }
}

#[tokio::test]
async fn only_a_client_gets_an_address_and_only_for_a_page() {
    let server = serve().await;
    let maker = maker(&server.hub).await;
    let page = maker.page(&server.hub, "one").await;
    let path = format!("/v1/artifacts/{}/view", page.id);
    let nobody = Client::new(&server.url, None).refused(Method::POST, &path, &json!({})).await;
    assert_eq!(nobody, (401, "token_missing".into()));
    let missing = server.client.refused(Method::POST, &path, &json!({ "version": 2 })).await;
    assert_eq!(missing, (404, "version_not_found".into()));
    let files = maker.send(&server.hub, &[("a.md", b"<script>")]).await;
    let text = maker.publish(&server.hub, NewVersion { files, ..titled("a") }).await.unwrap();
    let path = format!("/v1/artifacts/{}/view", text.id);
    let refused = server.client.refused(Method::POST, &path, &json!({})).await;
    assert_eq!(refused, (409, "not_a_page".into()));
    assert_eq!(server.client.send(Method::GET, "/view/x/", &Value::Null).await.0.as_u16(), 404);
}
