//! Carries one connection of a browser to the hub and back, without looking at what is in it.

use std::{io, time::Duration};

use bytes::Bytes;
use futures_util::{StreamExt, stream};
use http_body_util::{BodyExt, StreamBody};
use hyper::{
    Method, StatusCode,
    body::{Frame, Incoming},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, tcp::OwnedWriteHalf},
    time::timeout,
};
use tokio_util::io::ReaderStream;

use crate::viewer_hub::Hub;

const PART: usize = 16 * 1024;
/// Browsers open connections that they may never use.
const UNUSED: Duration = Duration::from_mins(1);
/// When the system has no more room for connections.
pub(crate) const PAUSE: Duration = Duration::from_millis(100);
const AWAY: &str = "Your hub can't be reached. This page tries again by itself.";
const CLOSED: &str = "This preview is closed. Open it from Huxflux again.";

pub(crate) async fn carry(stream: TcpStream, hub: &Hub, path: &str) {
    stream.set_nodelay(true).ok();
    let (mut from_browser, mut to_browser) = stream.into_split();
    let mut first = vec![0; PART];
    let Ok(Ok(length @ 1..)) = timeout(UNUSED, from_browser.read(&mut first)).await else { return };
    first.truncate(length);
    let rest = ReaderStream::with_capacity(from_browser, PART);
    let all = stream::iter([Ok(Bytes::from(first))]).chain(rest).map(|part| part.map(Frame::data));
    match hub.send(Method::POST, path, StreamBody::new(all).boxed_unsync()).await {
        Ok(answer) if answer.status().is_success() => {
            pass_on(answer.into_body(), &mut to_browser).await.ok();
        }
        Ok(answer) => {
            tracing::debug!("the hub refused a connection to a preview: {}", answer.status());
            let text = if answer.status() == StatusCode::NOT_FOUND { CLOSED } else { AWAY };
            to_browser.write_all(page(text).as_bytes()).await.ok();
        }
        Err(error) => {
            tracing::debug!("a preview can't be reached: {error}");
            to_browser.write_all(page(AWAY).as_bytes()).await.ok();
        }
    }
    to_browser.shutdown().await.ok();
}

/// Reads the next part only after the browser took the last one.
async fn pass_on(mut from: Incoming, to: &mut OwnedWriteHalf) -> io::Result<()> {
    while let Some(part) = from.frame().await {
        if let Ok(part) = part.map_err(io::Error::other)?.into_data() {
            to.write_all(&part).await?;
        }
    }
    Ok(())
}

/// Anyone on this device can see it, so it says nothing about the preview.
fn page(text: &str) -> String {
    let refresh = if text == AWAY { r#"<meta http-equiv="refresh" content="2">"# } else { "" };
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">{refresh}<title>Preview</title><body style="font:16px system-ui;margin:3rem"><p>{text}</p></body></html>"#
    );
    let head = "HTTP/1.1 502 Bad Gateway\r\ncontent-type: text/html; charset=utf-8\r\ncache-control: no-store\r\n\
                x-frame-options: DENY\r\nconnection: close";
    format!("{head}\r\ncontent-length: {}\r\n\r\n{html}", html.len())
}
