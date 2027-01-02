use huxflux_artifacts::NewVersion;
use reqwest::Method;
use serde_json::Value;

use crate::{
    support::{maker, titled},
    views::{Server, header, serve},
};

/// The name of the download, and its content.
async fn export(server: &Server, path: &str) -> (String, Vec<u8>) {
    let answer = server.client.request(Method::GET, path).send().await.unwrap();
    assert_eq!(answer.status(), 200, "{path}");
    assert_eq!(header(&answer, "content-type"), "application/octet-stream");
    assert!(header(&answer, "content-security-policy").contains("sandbox"));
    assert_eq!(header(&answer, "x-content-type-options"), "nosniff");
    let length: usize = header(&answer, "content-length").parse().unwrap();
    let name = header(&answer, "content-disposition");
    let content = answer.bytes().await.unwrap();
    assert_eq!(content.len(), length);
    (name.strip_prefix("attachment; filename*=UTF-8''").unwrap().to_owned(), content.into())
}

#[tokio::test]
async fn one_file_comes_as_itself_and_more_as_an_archive() {
    let server = serve().await;
    let maker = maker(&server.hub).await;
    let page = maker.page(&server.hub, "<b>1</b>").await;
    maker.next(&server.hub, page.id, 1, "<b>2</b>").await.unwrap();
    let path = format!("/v1/artifacts/{}/export", page.id);
    assert_eq!(export(&server, &path).await, ("Sales.html".into(), b"<b>2</b>".to_vec()));
    assert_eq!(export(&server, &format!("{path}?version=1")).await.1, b"<b>1</b>");

    let files = maker.send(&server.hub, &[("index.html", b"<script src=a.js>"), ("a.js", b"1")]).await;
    let site = maker.publish(&server.hub, NewVersion { files, ..titled("Sales: \u{e5}") }).await.unwrap();
    let (name, content) = export(&server, &format!("/v1/artifacts/{}/export", site.id)).await;
    assert_eq!(name, "Sales-%20%C3%A5.zip");
    let text = String::from_utf8_lossy(&content);
    assert!(text.starts_with("PK") && text.contains("a.js1") && text.contains("index.html<script src=a.js>"));
}

#[tokio::test]
async fn only_a_signed_in_client_exports_what_exists() {
    let server = serve().await;
    let id = maker(&server.hub).await.page(&server.hub, "1").await.id;
    let path = format!("/v1/artifacts/{id}/export");
    assert_eq!(server.load(&path).await.status(), 401);
    let refused = async |path: &str| server.client.refused(Method::GET, path, &Value::Null).await;
    assert_eq!(refused(&format!("{path}?version=2")).await, (404, "version_not_found".into()));
    let other = "/v1/artifacts/art_00000000000000000000000000000000/export";
    assert_eq!(refused(other).await, (404, "artifact_not_found".into()));
}
