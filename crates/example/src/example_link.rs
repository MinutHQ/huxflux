//! Connects the runner to the hub, both in this program.

use futures_util::{SinkExt, StreamExt};
use huxflux_runner::{Channel, Runner, Timing};
use tokio::{net::TcpStream, sync::mpsc};
use tokio_tungstenite::{
    client_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const QUEUE: usize = 256;

/// Ends when the hub does.
pub(crate) async fn connect(runner: &Runner, hub: &str, token: &str) -> anyhow::Result<()> {
    let mut request = format!("ws://{hub}/v1/runner").into_client_request()?;
    request.headers_mut().insert("authorization", format!("Bearer {token}").parse()?);
    let (socket, _) = client_async(request, TcpStream::connect(hub).await?).await?;
    let (mut sink, mut stream) = socket.split();
    let (sender, incoming) = mpsc::channel(QUEUE);
    let (outgoing, mut receiver) = mpsc::channel(QUEUE);
    let receive = async move {
        while let Some(Ok(message)) = stream.next().await {
            let Message::Text(text) = message else { continue };
            sender.send(serde_json::from_str(&text)?).await?;
        }
        anyhow::Ok(())
    };
    let send = async move {
        while let Some(message) = receiver.recv().await {
            sink.send(Message::text(serde_json::to_string(&message)?)).await?;
        }
        anyhow::Ok(())
    };
    let serve = async {
        let ended = runner.serve(Channel { incoming, outgoing }, Timing::default()).await;
        ended.map(drop).map_err(|error| anyhow::anyhow!("{error}"))
    };
    tokio::select! { ended = receive => ended, ended = send => ended, ended = serve => ended }
}
