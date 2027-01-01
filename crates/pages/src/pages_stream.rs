//! Shows the browser to whoever watches, and passes on what the user does there.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use huxflux_protocol::ScreenInput;
use huxflux_sandbox::{Back, Stream};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Error, Message, protocol::WebSocketConfig},
};

use crate::{
    pages_driver::StreamAt,
    pages_messages::{News, heard, messages, seen},
    pages_user::Steps,
};

const PATIENCE: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_secs(1);
/// A page can log as much as it likes, and that comes this way too.
const LARGEST: usize = 8 * 1024 * 1024;

type Socket = WebSocketStream<Box<dyn Stream>>;

/// Never ends by itself. Connected only while somebody watches, because the driver takes pictures as long as it is.
pub(crate) async fn show(steps: Steps, back: Back, at: StreamAt) {
    let session = &steps.session;
    let mut is_shown = true;
    loop {
        session.until_watched().await;
        match timeout(PATIENCE, connect(&back, &at)).await {
            Ok(Some(mut socket)) => {
                if !std::mem::replace(&mut is_shown, true) {
                    session.runs();
                }
                pass_on(&steps, &mut socket).await.ok();
                timeout(PAUSE, socket.close(None)).await.ok();
            }
            _ => {
                if std::mem::take(&mut is_shown) {
                    session.cannot_be_shown("The browser gives no picture. The agent can still use it.");
                }
            }
        }
        sleep(PAUSE).await;
    }
}

async fn connect(back: &Back, at: &StreamAt) -> Option<Socket> {
    let stream = back.connect(at.port).await.ok()??;
    let limits = WebSocketConfig::default().max_message_size(Some(LARGEST)).max_frame_size(Some(LARGEST));
    let address = format!("ws://127.0.0.1:{}{}", at.port, at.path);
    client_async_with_config(address, stream, Some(limits)).await.ok().map(|(socket, _)| socket)
}

async fn pass_on(steps: &Steps, socket: &mut Socket) -> Result<(), Error> {
    let session = &steps.session;
    loop {
        tokio::select! {
            biased;
            Some(inputs) = session.next_inputs() => {
                if inputs.is_too_late() {
                    continue;
                }
                match done(&inputs.inputs, steps, socket).await? {
                    Ok(()) => inputs.sent(),
                    Err(why) => inputs.refused(why),
                }
            }
            message = socket.next() => match message.transpose()? {
                Some(Message::Text(text)) => match heard(&text) {
                    Some(News::Picture { number, picture }) => {
                        session.shows(picture);
                        // The next one that it sends is the newest then.
                        socket.send(Message::text(seen(number))).await?;
                    }
                    Some(News::Address(address)) => session.is_at(address),
                    None => {}
                },
                Some(_) => {}
                None => return Ok(()),
            },
            () = session.until_left() => return Ok(()),
        }
    }
}

/// Outside is whether the browser can still be used, and inside whether this was done.
async fn done(
    inputs: &[ScreenInput],
    steps: &Steps,
    socket: &mut Socket,
) -> Result<huxflux_kernel::Result<()>, Error> {
    for input in inputs {
        if input.is_step() {
            socket.flush().await?;
            if let Err(why) = steps.begin(input).await {
                return Ok(Err(why));
            }
        }
        for message in messages(input) {
            socket.feed(Message::text(message.to_string())).await?;
        }
    }
    socket.flush().await.map(Ok)
}
