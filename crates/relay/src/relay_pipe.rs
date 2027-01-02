use std::time::Duration;

use axum::{
    body::Bytes,
    extract::ws::{Message, WebSocket},
};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split},
    select,
    time::{MissedTickBehavior, interval, timeout},
};

pub(crate) const PING: Duration = Duration::from_secs(20);
/// Longer than two pings. Then the other side is gone, or doesn't read what it gets.
pub(crate) const SILENCE: Duration = Duration::from_secs(50);
pub(crate) const LARGEST: usize = 256 * 1024;

/// Passes bytes on in both directions until one side ends. It reads only as fast as the other side takes them.
pub(crate) async fn pipe(one: WebSocket, other: WebSocket) {
    let ((mut to_one, from_one), (mut to_other, from_other)) = (one.split(), other.split());
    select! {
        () = pass_on(from_one, &mut to_other) => {}
        () = pass_on(from_other, &mut to_one) => {}
    }
    let close = async |sink: &mut (dyn Sink<Message, Error = axum::Error> + Send + Unpin)| {
        timeout(SILENCE, sink.close()).await.ok();
    };
    tokio::join!(close(&mut to_one), close(&mut to_other));
}

async fn pass_on(
    mut from: impl Stream<Item = Result<Message, axum::Error>> + Unpin,
    to: &mut (impl Sink<Message> + Unpin),
) {
    let mut pings = interval(PING);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let message = select! {
            next = timeout(SILENCE, from.next()) => match next {
                Ok(Some(Ok(Message::Binary(bytes)))) => Message::Binary(bytes),
                // Pongs show that the other side is there. The library answers pings.
                Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
                _ => return,
            },
            _ = pings.tick() => Message::Ping(Bytes::new()),
        };
        if !matches!(timeout(SILENCE, to.send(message)).await, Ok(Ok(()))) {
            return;
        }
    }
}

/// The same for a stranger, whose `io` is a bare connection. `first` was read from it already.
/// A quiet one may stay, because the hub ends those that wait for nothing.
pub(crate) async fn pipe_bytes(
    first: Vec<u8>,
    io: impl AsyncRead + AsyncWrite + Unpin,
    mut other: WebSocket,
) {
    if !matches!(timeout(SILENCE, other.send(Message::Binary(first.into()))).await, Ok(Ok(()))) {
        return;
    }
    let ((mut from_io, mut to_io), (mut to_hub, mut from_hub)) = (split(io), other.split());
    select! {
        () = send_bytes(&mut from_io, &mut to_hub) => {}
        () = write_bytes(&mut from_hub, &mut to_io) => {
            timeout(SILENCE, to_io.shutdown()).await.ok();
        }
    }
    timeout(SILENCE, to_hub.close()).await.ok();
}

async fn send_bytes(from: &mut (impl AsyncRead + Unpin), to: &mut (impl Sink<Message> + Unpin)) {
    let mut pings = interval(PING);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let message = select! {
            size = from.read(&mut buffer) => match size.ok().and_then(|size| buffer.get(..size)) {
                Some(bytes) if !bytes.is_empty() => Message::Binary(Bytes::copy_from_slice(bytes)),
                _ => return,
            },
            _ = pings.tick() => Message::Ping(Bytes::new()),
        };
        if !matches!(timeout(SILENCE, to.send(message)).await, Ok(Ok(()))) {
            return;
        }
    }
}

async fn write_bytes(
    from: &mut (impl Stream<Item = Result<Message, axum::Error>> + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
) {
    loop {
        let bytes = match timeout(SILENCE, from.next()).await {
            Ok(Some(Ok(Message::Binary(bytes)))) => bytes,
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
            _ => return,
        };
        if !matches!(timeout(SILENCE, to.write_all(&bytes)).await, Ok(Ok(()))) {
            return;
        }
    }
}
