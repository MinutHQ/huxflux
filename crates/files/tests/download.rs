use axum::{
    body::Body,
    http::{Request, Response},
};
use huxflux_kernel::FileHash;

use crate::support::{Hub, bytes, hub};

async fn get(hub: &Hub, hash: FileHash, query: &str, range: &str) -> Response<Body> {
    let request = Request::get(format!("/v1/files/{hash}{query}")).header("range", range);
    hub.ask(&hub.user, request.body(Body::empty()).unwrap()).await
}

fn header<'a>(response: &'a Response<Body>, name: &str) -> &'a str {
    response.headers()[name].to_str().unwrap()
}

#[tokio::test]
async fn a_download_can_continue() {
    let hub = hub().await;
    let hash = hub.upload(&hub.user, b"hello world").await;
    let rest = get(&hub, hash, "", "bytes=6-").await;
    assert_eq!((rest.status().as_u16(), header(&rest, "content-range")), (206, "bytes 6-10/11"));
    assert_eq!(bytes(rest).await, b"world");
    assert_eq!(get(&hub, hash, "", "bytes=20-").await.status().as_u16(), 416);
}

#[tokio::test]
async fn a_page_from_an_agent_is_never_shown_as_a_page() {
    let hub = hub().await;
    let page = hub.upload(&hub.user, b"<script>steal()</script>").await;
    let response = get(&hub, page, "?name=a%20b.html", "bytes=0-").await;
    assert_eq!(header(&response, "content-type"), "application/octet-stream");
    assert_eq!(header(&response, "content-disposition"), "attachment; filename*=UTF-8''a%20b.html");
    assert_eq!(header(&response, "x-content-type-options"), "nosniff");
    assert_eq!(header(&response, "content-security-policy"), "default-src 'none'; sandbox");

    let image = hub.upload(&hub.user, b"GIF89a").await;
    let response = get(&hub, image, "", "bytes=0-").await;
    assert_eq!(header(&response, "content-type"), "image/gif");
    assert_eq!(header(&response, "content-disposition"), "inline");
}
