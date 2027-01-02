use std::{sync::Arc, time::Duration};

use axum::http::StatusCode;
use futures_util::{SinkExt, StreamExt};
use huxflux_previews::PreviewReach;
use reqwest::Method;
use serde_json::Value;
use tokio::{
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use tokio_rustls::{TlsAcceptor, rustls};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::client::IntoClientRequest};

use crate::support::{BIG, Browser, Place, app};

const SOON: Duration = Duration::from_secs(10);

/// Opens a `WebSocket` like a page of the preview, or of `origin`.
pub(crate) async fn socket(
    browser: &Browser,
    origin: &str,
) -> Result<WebSocketStream<TcpStream>, tokio_tungstenite::tungstenite::Error> {
    let address = browser.origin.strip_prefix("http://").unwrap();
    let mut request = format!("ws://{address}/socket").into_client_request().unwrap();
    request.headers_mut().insert("cookie", browser.cookie.parse().unwrap());
    request.headers_mut().insert("origin", origin.parse().unwrap());
    let port = address.rsplit_once(':').unwrap().1;
    let stream = TcpStream::connect(format!("127.0.0.1:{port}")).await.unwrap();
    client_async(request, stream).await.map(|(socket, _)| socket)
}

#[tokio::test]
async fn a_server_believes_that_the_browser_is_at_localhost() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    let request = browser.ask(Method::POST, "/headers?a=1").header("origin", &browser.origin);
    let answer = request.header("x-forwarded-for", "10.0.0.1").send().await.unwrap();
    assert_eq!(answer.headers()["set-cookie"], "theirs=1");
    let seen: Value = answer.json().await.unwrap();
    assert_eq!(seen["host"], format!("localhost:{port}"));
    assert_eq!(seen["origin"], format!("http://localhost:{port}"));
    assert_eq!((&seen["cookie"], &seen["x-forwarded-for"]), (&Value::Null, &Value::Null), "{seen}");
}

#[tokio::test]
async fn addresses_of_the_server_lead_to_the_preview() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    let own = &browser.origin;
    assert_eq!(browser.text("/").await, format!(r#"<script src="{own}/a.js"></script>"#));
    let away = browser.get("/away").await;
    assert_eq!(
        (away.status(), away.headers()["location"].to_str().unwrap()),
        (StatusCode::FOUND, format!("{own}/login?to=1").as_str())
    );
}

#[tokio::test]
async fn big_files_pass_in_both_directions() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    let big = browser.get("/big").await.bytes().await.unwrap();
    assert!(big.len() == BIG && big.iter().all(|byte| *byte == 7));
    let sent = browser.ask(Method::POST, "/upload").body(big).send().await.unwrap();
    assert_eq!(sent.text().await.unwrap(), BIG.to_string());
}

#[tokio::test]
async fn an_answer_that_never_ends_arrives_bit_by_bit() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    let mut answer = browser.get("/news").await;
    let first = timeout(SOON, answer.chunk()).await.unwrap().unwrap().unwrap();
    assert_eq!(first, "data: 1\n\n");
}

#[tokio::test]
async fn a_websocket_works_until_the_preview_closes() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let opened = place.try_open("agent", port, PreviewReach::ThisComputer).await.unwrap();
    let browser = Browser::enter(&opened).await;
    let mut socket = socket(&browser, &browser.origin).await.unwrap();
    socket.send("reload".into()).await.unwrap();
    assert_eq!(timeout(SOON, socket.next()).await.unwrap().unwrap().unwrap().to_text().unwrap(), "reload!");

    assert!(place.previews.close(opened.preview.id));
    let ended = timeout(SOON, socket.next()).await.unwrap();
    assert!(!matches!(ended, Some(Ok(_))), "{ended:?}");
    assert!(browser.ask(Method::GET, "/").send().await.is_err(), "nothing listens there any more");
    assert!(!place.previews.close(opened.preview.id));
}

#[tokio::test]
async fn a_server_can_restart_even_with_encryption() {
    let place = Place::new();
    let (port, server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    assert_eq!(browser.get("/").await.status(), StatusCode::OK);
    server.abort();
    server.await.unwrap_err();
    // What is still connected to it ends with the task that served it, a moment later.
    let until = async |wanted: StatusCode| {
        let waiting = async {
            while browser.get("/away").await.status() != wanted {
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(SOON, waiting).await.unwrap_or_else(|_| panic!("never {wanted}"));
    };
    place.ports.0.lock().unwrap().remove(&port);
    sleep(Duration::from_millis(1200)).await;
    until(StatusCode::BAD_GATEWAY).await;
    let waiting = browser.text("/").await;
    assert!(waiting.contains("refresh") && waiting.contains(&port.to_string()), "{waiting}");

    let made = rcgen::generate_simple_self_signed(["somewhere.else".to_owned()]).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider);
    let config = config.with_safe_default_protocol_versions().unwrap().with_no_client_auth();
    let acceptor =
        TlsAcceptor::from(Arc::new(config.with_single_cert(vec![made.cert.der().clone()], key).unwrap()));
    let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(stream) = acceptor.accept(stream).await else { return };
                let app = hyper_util::service::TowerToHyperService::new(app(port));
                let stream = hyper_util::rt::TokioIo::new(stream);
                hyper::server::conn::http1::Builder::new().serve_connection(stream, app).await.ok();
            });
        }
    });
    place.ports.0.lock().unwrap().insert(port, "agent".into());
    until(StatusCode::FOUND).await;
    let seen: Value = browser
        .ask(Method::GET, "/headers")
        .header("referer", format!("{}/x", browser.origin))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(seen["referer"], format!("https://localhost:{port}/x"));
}

#[tokio::test]
async fn asking_again_gives_another_link_to_the_same_preview() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let wanted = || huxflux_previews::NewPreview {
        workspace: "wsp_00000000000070008000000000000001".parse().unwrap(),
        process: "agent".into(),
        port,
        reach: PreviewReach::ThisComputer,
        address: None,
        device_port: None,
    };
    let machine = huxflux_kernel::MachineId::generate();
    let first = place.previews.open(&place.web, "app", machine, wanted()).await.unwrap();
    let second = place.previews.open(&place.web, "app", machine, wanted()).await.unwrap();
    assert_eq!(first.preview, second.preview);
    assert_eq!(place.previews.list(), std::slice::from_ref(&first.preview));
    let one_more = place.previews.link(&place.web, "app", first.preview.id).unwrap();
    for url in [&first.link.url, &second.link.url, &one_more.url] {
        assert_eq!(
            Browser::http(&first.preview.origin).get(url).send().await.unwrap().status(),
            StatusCode::OK
        );
    }
}
