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
    pages_awaited::Awaited,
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

/// Also ends when a new page has no picture, because the driver asks the browser again when we come back.
async fn pass_on(steps: &Steps, socket: &mut Socket) -> Result<(), Error> {
    let session = &steps.session;
    let (mut known, mut picture) = (None, Awaited::default());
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
                    Some(News::Picture { number, picture: newest }) => {
                        picture.came();
                        session.shows(newest);
                        // The next one that it sends is the newest then.
                        socket.send(Message::text(seen(number))).await?;
                    }
                    Some(News::Address(address)) => {
                        if known.as_ref() != Some(&address) {
                            known = Some(address.clone());
                            picture.opened();
                        }
                        session.is_at(address);
                    }
                    None => {}
                },
                Some(_) => {}
                None => return Ok(()),
            },
            () = session.until_left() => return Ok(()),
            () = picture.is_missing() => return Ok(()),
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

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use tokio::io::{DuplexStream, duplex};
    use tokio_tungstenite::tungstenite::protocol::Role;

    use super::*;

    fn url(address: &str) -> Value {
        json!({ "type": "url", "url": address })
    }

    fn tabs(address: &str) -> Value {
        json!({ "type": "tabs", "tabs": [{ "active": true, "url": address }] })
    }

    fn frame(number: u64) -> Value {
        let size = json!({ "deviceWidth": 1280, "deviceHeight": 720 });
        json!({ "type": "frame", "seq": number, "data": "/9j/4AAQ", "metadata": size })
    }

    /// Whether it would come back to the driver after that, while somebody still watches.
    async fn comes_back_after(said: &[Value]) -> bool {
        let steps = Steps::watched().await;
        let (ours, theirs) = duplex(4096);
        let ours: Box<dyn Stream> = Box::new(ours);
        let mut ours = WebSocketStream::from_raw_socket(ours, Role::Client, None).await;
        let mut driver: WebSocketStream<DuplexStream> =
            WebSocketStream::from_raw_socket(theirs, Role::Server, None).await;
        for message in said {
            driver.send(Message::text(message.to_string())).await.unwrap();
        }
        timeout(PAUSE * 2, pass_on(&steps, &mut ours)).await.is_ok()
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_without_a_picture_is_asked_for_again() {
        let (old, new) = ("http://localhost/old", "http://localhost/new");
        for (said, comes_back) in [
            (vec![], false),
            (vec![tabs(old), frame(1)], false),
            (vec![tabs(old), frame(1), url(new)], true),
            (vec![tabs("about:blank"), url(new)], true),
            (vec![tabs(old), frame(1), url(new), frame(2), tabs(new)], false),
        ] {
            assert_eq!(comes_back_after(&said).await, comes_back, "{said:?}");
        }
    }
}
