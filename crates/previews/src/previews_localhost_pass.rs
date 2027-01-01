//! Passes one connection of a device on to a port of a workspace, and never looks at what is in it.

use std::{io, sync::Arc};

use axum::{
    body::Body,
    extract::ws::{Message, WebSocket},
};
use futures_util::{SinkExt, StreamExt, TryStreamExt, stream};
use huxflux_web::Web;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy, split},
    select,
    sync::OwnedSemaphorePermit,
};
use tokio_util::{
    io::{ReaderStream, StreamReader},
    sync::CancellationToken,
};

use crate::{previews_localhost::Shared, previews_servers::Stream};

const PART: usize = 64 * 1024;
/// What a device can send at once.
pub(crate) const LARGEST: usize = 256 * 1024;

/// For HTTP/2. The end of `sent` is the end of what the device says. An answer that breaks off is an error, so that the
/// device can tell it from the end.
pub(crate) fn pass(
    web: &Web,
    shared: &Shared,
    place: OwnedSemaphorePermit,
    server: Box<dyn Stream>,
    sent: Body,
) -> Body {
    let (from_server, mut to_server) = split(server);
    let (given_up, end) = (CancellationToken::new(), shared.end.clone());
    let guard = given_up.clone().drop_guard();
    let broken = end.clone();
    web.tasks.spawn(async move {
        let mut sent = StreamReader::new(sent.into_data_stream().map_err(io::Error::other));
        let taking = async {
            // One that takes nothing more can still have something to say.
            if copy(&mut sent, &mut to_server).await.is_ok() {
                to_server.shutdown().await.ok();
            }
            given_up.cancelled().await;
        };
        select! {
            () = taking => {}
            () = end.cancelled() => {}
        }
        drop(place);
    });
    let ended = broken.clone();
    let answer = ReaderStream::with_capacity(from_server, PART)
        .take_until(async move { ended.cancelled().await })
        .chain(stream::iter([()]).filter_map(move |()| {
            let is_broken = broken.is_cancelled();
            async move { is_broken.then(|| Err(io::ErrorKind::ConnectionReset.into())) }
        }))
        .inspect(move |_| {
            // Dropped with the answer, when the device doesn't want the rest of it.
            let _ = &guard;
        });
    Body::from_stream(answer)
}

/// For a hub in reach, without HTTP/2. Each side says with an empty message that it has said everything.
pub(crate) async fn pass_socket(
    shared: Arc<Shared>,
    place: OwnedSemaphorePermit,
    server: Box<dyn Stream>,
    socket: WebSocket,
) {
    let (mut from_server, mut to_server) = split(server);
    let (mut to_device, mut from_device) = socket.split();
    let sends = async {
        loop {
            let mut part = Vec::with_capacity(PART);
            // Without an empty message, the device knows that it broke off.
            let Ok(length) = from_server.read_buf(&mut part).await else { return };
            if to_device.send(Message::Binary(part.into())).await.is_err() || length == 0 {
                return;
            }
        }
    };
    let takes = async {
        while let Some(Ok(message)) = from_device.next().await {
            // A server that takes nothing more can still have something to say, so a failure changes nothing here.
            match message {
                Message::Binary(part) if part.is_empty() => to_server.shutdown().await.ok(),
                Message::Binary(part) => to_server.write_all(&part).await.ok(),
                Message::Close(_) => return,
                _ => None,
            };
        }
    };
    select! {
        () = sends => {}
        () = takes => {}
        () = shared.end.cancelled() => {}
    }
    to_device.close().await.ok();
    drop(place);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::body::{Bytes, to_bytes};
    use huxflux_kernel::{MachineId, WorkspaceId};
    use huxflux_store::Store;
    use tokio::{
        io::{DuplexStream, duplex},
        time::timeout,
    };

    use super::*;
    use crate::previews_localhost::{Localhosts, new_localhost};

    fn start(sent: Body) -> (Arc<Shared>, Body, DuplexStream, tempfile::TempDir) {
        let folder = tempfile::TempDir::new().unwrap();
        let web = Web::new(Store::open(&folder.path().join("hub.db"), &[]).unwrap().0);
        let new = new_localhost(WorkspaceId::generate(), MachineId::generate(), "app".into(), 0);
        let shared = Localhosts::default().add(new, CancellationToken::new()).unwrap();
        let (near, far) = duplex(1024);
        let body = pass(&web, &shared, shared.place().unwrap(), Box::new(near), sent);
        (shared, body, far, folder)
    }

    #[tokio::test]
    async fn a_server_answers_after_the_device_said_everything() {
        let (_shared, body, mut server, _folder) = start(Body::from("all of it"));
        let serving = async {
            let mut heard = String::new();
            server.read_to_string(&mut heard).await.unwrap();
            server.write_all(format!("heard {heard}").as_bytes()).await.unwrap();
            drop(server);
        };
        let (answer, ()) = tokio::join!(to_bytes(body, 1000), serving);
        assert_eq!(answer.unwrap(), "heard all of it");
    }

    #[tokio::test]
    async fn what_is_turned_off_breaks_off_and_does_not_look_complete() {
        let (shared, body, mut server, _folder) =
            start(Body::from_stream(stream::pending::<io::Result<Bytes>>()));
        server.write_all(b"half").await.unwrap();
        let mut answer = body.into_data_stream();
        assert_eq!(answer.next().await.unwrap().unwrap(), "half");
        shared.end.cancel();
        assert!(answer.next().await.unwrap().is_err());
        assert_eq!(timeout(Duration::from_secs(5), server.read(&mut [0])).await.unwrap().unwrap(), 0);
    }

    #[tokio::test]
    async fn a_server_hears_when_the_device_goes_away() {
        let (shared, body, mut server, _folder) = start(Body::from("x"));
        assert_eq!(server.read_u8().await.unwrap(), b'x');
        drop(body);
        let gone = async { while server.write_all(&[0; 1024]).await.is_ok() {} };
        timeout(Duration::from_secs(5), gone).await.unwrap();
        assert!(!shared.end.is_cancelled());
    }
}
