//! How an app reaches the hub for this: through the relay, or directly at home.

use std::{io, time::Duration};

use bytes::Bytes;
use futures_util::{StreamExt, stream::BoxStream};
use http_body_util::{BodyDataStream, BodyExt, Collected, Limited, StreamBody};
use hyper::{Method, Response, body::Body, body::Frame, body::Incoming};
use serde::Deserialize;
use serde_json::json;
use tokio::{
    io::AsyncWriteExt,
    net::{
        TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
};
use tokio_util::io::ReaderStream;

use crate::viewer_hub::{Hub, whole};

pub const PART: usize = 64 * 1024;
const LARGEST_REFUSAL: usize = 64 * 1024;

pub type Told = BoxStream<'static, io::Result<Bytes>>;

/// Why the ports of a workspace can't be had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: String,
    pub message: String,
    /// The hub said no. Otherwise it can work later.
    pub is_final: bool,
}

#[async_trait::async_trait]
pub trait Way: Send + Sync {
    /// Sends `content` to `/v1/localhost`, and returns what the hub tells from then on.
    async fn follow(&self, content: serde_json::Value) -> Result<Told, Refusal>;

    /// Carries one connection, both ways at once, over the address `path`. An error is one that broke off.
    async fn pass(&self, path: &str, local: Local) -> io::Result<()>;
}

/// A connection of a program on this device.
pub struct Local {
    pub from: OwnedReadHalf,
    pub to: Back,
}

/// What the program gets. Unless it is finished, it ends with a reset, because a browser takes anything else for a
/// complete answer.
pub struct Back(Option<OwnedWriteHalf>);

impl Local {
    pub(crate) fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        let (from, to) = stream.into_split();
        Ok(Self { from, to: Back(Some(to)) })
    }
}

impl Back {
    pub async fn write(&mut self, part: &[u8]) -> io::Result<()> {
        self.0.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write_all(part).await
    }

    /// After everything was passed on.
    pub async fn finish(mut self) -> io::Result<()> {
        self.0.take().ok_or(io::ErrorKind::BrokenPipe)?.shutdown().await
    }
}

impl Drop for Back {
    fn drop(&mut self) {
        let Some(to) = self.0.take() else { return };
        to.as_ref().set_zero_linger().ok();
        // Or this half would say that everything is fine.
        to.forget();
    }
}

#[derive(Deserialize)]
struct Refused {
    error: Details,
}

#[derive(Deserialize)]
struct Details {
    code: String,
    message: String,
}

#[async_trait::async_trait]
impl Way for Hub {
    async fn follow(&self, content: serde_json::Value) -> Result<Told, Refusal> {
        let sent = self.send(Method::POST, "/v1/localhost", whole(content.to_string().into())).await;
        let answer = sent.map_err(|error| Refusal {
            code: error.code().into(),
            message: error.message().into(),
            is_final: false,
        })?;
        told(answer).await
    }

    async fn pass(&self, path: &str, Local { from, mut to }: Local) -> io::Result<()> {
        let sent = ReaderStream::with_capacity(from, PART).map(|part| part.map(Frame::data));
        let answer = self.send(Method::POST, path, StreamBody::new(sent).boxed_unsync()).await;
        let answer: Response<Incoming> = answer.map_err(|error| io::Error::other(error.to_string()))?;
        if !answer.status().is_success() {
            return Err(io::Error::other(format!("the hub answered {}", answer.status())));
        }
        let mut parts = BodyDataStream::new(answer.into_body());
        while let Some(part) = parts.next().await {
            to.write(&part.map_err(io::Error::other)?).await?;
        }
        to.finish().await
    }
}

/// Reads why, if the hub refused.
pub async fn told<B>(answer: Response<B>) -> Result<Told, Refusal>
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let (status, body) = (answer.status(), answer.into_body());
    if status.is_success() {
        return Ok(BodyDataStream::new(body).map(|part| part.map_err(io::Error::other)).boxed());
    }
    let content = Limited::new(body, LARGEST_REFUSAL).collect().await.map(Collected::to_bytes);
    let refused = serde_json::from_slice::<Refused>(&content.unwrap_or_default());
    let Refused { error: Details { code, message } } = refused.unwrap_or_else(|_| Refused {
        error: Details { code: "unclear_answer".into(), message: format!("The hub answered {status}.") },
    });
    // A workspace that isn't ready yet will be.
    let can_pass = status.is_server_error() || code == "workspace_not_ready";
    Err(Refusal { code, message, is_final: !can_pass })
}

pub(crate) fn content(workspace: &str) -> serde_json::Value {
    json!({ "workspace": workspace })
}

/// What counts as silence: the hub says something every ten seconds.
pub(crate) const SILENCE: Duration = Duration::from_secs(25);
