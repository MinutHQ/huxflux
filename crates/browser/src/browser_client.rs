use std::{
    convert::Infallible,
    pin::Pin,
    task::{Context, Poll, ready},
};

use bytes::Bytes;
use http_body_util::BodyExt;
use huxflux_kernel::{Error, Result};
use huxflux_tunnel::{Identity, PublicKey, connect};
use hyper::{
    HeaderMap, Method, Request, StatusCode, Uri,
    body::{Body, Frame, Incoming},
    client::conn::http1::{SendRequest, handshake},
};
use hyper_util::rt::TokioIo;
use tokio::sync::mpsc::{Receiver, Sender, channel};

use crate::browser_wire::Wire;

/// The content of a request, in parts.
pub struct Upload(Receiver<Bytes>);

impl Body for Upload {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let part = ready!(self.0.poll_recv(context));
        Poll::Ready(part.map(|part| Ok(Frame::data(part))))
    }
}

/// One connection to the hub, which carries one request after the other.
pub struct Client(SendRequest<Upload>);

impl Client {
    /// Also returns the work that keeps it going. It is done when the connection ends.
    pub async fn open(
        wire: Wire,
        own: &Identity,
        hub: PublicKey,
    ) -> Result<(Self, impl Future<Output = ()> + use<>)> {
        let io = TokioIo::new(connect(wire, own, hub).await?);
        let (sender, work) = handshake(io).await.map_err(|error| lost(&error))?;
        Ok((Self(sender), async { work.await.unwrap_or_default() }))
    }

    /// Send the content through the `Sender`, and drop it at the end. `headers` must have its length.
    pub fn request(
        &mut self,
        method: Method,
        path: Uri,
        headers: HeaderMap,
    ) -> (Sender<Bytes>, impl Future<Output = Result<Answer>> + use<>) {
        let (sender, parts) = channel(1);
        let mut request = Request::new(Upload(parts));
        *request.method_mut() = method;
        *request.uri_mut() = path;
        *request.headers_mut() = headers;
        let answer = self.0.send_request(request);
        (sender, async {
            let (head, content) = answer.await.map_err(|error| lost(&error))?.into_parts();
            Ok(Answer { status: head.status, headers: head.headers, content })
        })
    }

    /// Waits until the next request can be sent. False if that will never be.
    pub async fn is_usable(&mut self) -> bool {
        self.0.ready().await.is_ok()
    }
}

pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    content: Incoming,
}

impl Answer {
    /// The next part of the content.
    pub async fn next(&mut self) -> Result<Option<Bytes>> {
        while let Some(frame) = self.content.frame().await {
            if let Ok(part) = frame.map_err(|error| lost(&error))?.into_data() {
                return Ok(Some(part));
            }
        }
        Ok(None)
    }
}

fn lost(error: &hyper::Error) -> Error {
    Error::not_found("connection_lost", format!("The connection to the hub was lost: {error}."))
}
