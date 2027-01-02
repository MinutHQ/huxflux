//! A connection of a browser that arrives inside a request of an app, instead of at a port.

use std::{io, sync::Arc};

use axum::body::Body;
use futures_util::{StreamExt, TryStreamExt};
use huxflux_kernel::{Error, ErrorKind, Result};
use huxflux_web::Web;
use tokio::{
    io::{AsyncWriteExt, copy, duplex, split},
    join, select,
};
use tokio_util::{
    io::{ReaderStream, StreamReader},
    sync::CancellationToken,
};

use crate::{previews_listener::connection, previews_state::Open};

/// In each direction. What a slow browser doesn't take stays with the server.
const BUFFER: usize = 64 * 1024;

/// Treats what comes in `sent` like a connection to the preview's own port, and returns what goes back.
pub(crate) fn carry(web: &Web, open: Arc<Open>, sent: Body) -> Result<Body> {
    let place = Arc::clone(&open.room).try_acquire_owned().map_err(|_| {
        let text = "This preview has too many connections.";
        Error::new(ErrorKind::Limited, "too_many_connections", text)
    })?;
    let (near, far) = duplex(BUFFER);
    let (answer, mut to_preview) = split(far);
    let given_up = CancellationToken::new();
    let (guard, end, clock) = (given_up.clone().drop_guard(), open.end.clone(), web.store.clock.clone());
    web.tasks.spawn(async move {
        let mut sent = StreamReader::new(sent.into_data_stream().map_err(io::Error::other));
        let taking = async {
            if copy(&mut sent, &mut to_preview).await.is_ok() {
                // The browser has said everything, and still listens.
                to_preview.shutdown().await.ok();
            } else {
                // The app is gone.
                given_up.cancel();
            }
        };
        select! {
            _ = async { join!(connection(near, open, clock), taking) } => {}
            () = end.cancelled() => {}
            () = given_up.cancelled() => {}
        }
        drop(place);
    });
    // Dropped with the answer, when the app doesn't want the rest of it.
    let answer = ReaderStream::with_capacity(answer, BUFFER / 4).inspect(move |_| {
        let _ = &guard;
    });
    Ok(Body::from_stream(answer))
}
