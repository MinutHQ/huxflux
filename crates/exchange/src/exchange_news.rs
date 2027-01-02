//! Waiting for what others enter in a page. Nobody asks the database again until something happened.

use std::time::Duration;

use huxflux_artifacts::{Visitor, record_changes};
use huxflux_commonartifacts::RecordChanges;
use huxflux_kernel::{ArtifactId, Result};
use huxflux_protocol::Event;
use huxflux_web::Web;
use tokio::{
    sync::broadcast::error::RecvError,
    time::{Instant, sleep_until},
};

/// Before anything between both sides ends a connection that says nothing.
const LONGEST: Duration = Duration::from_secs(50);

/// From where on, and how long to wait if there is nothing yet.
pub(crate) struct Since {
    pub(crate) after: String,
    pub(crate) wait: Duration,
}

/// Anything else about the artifact counts, such as a version with other rules or less access.
fn matters(event: &Event, topic: &str, collection: &str) -> bool {
    let is_here = || event.data.get("collection").is_some_and(|changed| changed == collection);
    event.topic == topic && (event.kind != "artifact.data_changed" || is_here())
}

/// Answers as soon as there is something that this one may see, or sooner if the hub stops.
pub(crate) async fn news(
    web: &Web,
    visitor: &Visitor,
    id: ArtifactId,
    collection: &str,
    Since { mut after, wait }: Since,
) -> Result<RecordChanges> {
    let until = Instant::now() + wait.min(LONGEST);
    // Before reading, so that nothing falls in between.
    let mut events = web.store.subscribe();
    let topic = format!("artifact:{id}");
    loop {
        let (visitor, name) = (visitor.clone(), collection.to_owned());
        let read = web.store.read(move |connection| record_changes(connection, &visitor, id, &name, &after));
        let found = read.await?;
        if !found.changed.is_empty() || !found.removed.is_empty() {
            return Ok(found);
        }
        loop {
            tokio::select! {
                () = web.stop.cancelled() => return Ok(found),
                () = sleep_until(until) => return Ok(found),
                event = events.recv() => match event {
                    Ok(event) if matters(&event, &topic, collection) => break,
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => break,
                    Err(RecvError::Closed) => return Ok(found),
                },
            }
        }
        after = found.after;
    }
}
