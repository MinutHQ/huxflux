//! What a device hears while it has the ports of a workspace. They end with this stream.

use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::response::sse::{Event as Frame, KeepAlive, KeepAliveStream, Sse};
use futures_util::{Stream, stream::unfold};
use huxflux_kernel::{LocalhostId, Result};
use huxflux_protocol::{Event, ShownPlace};
use huxflux_store::NewEvent;
use huxflux_web::Web;
use tokio::{
    select,
    sync::broadcast::{Receiver, error::RecvError},
    time::sleep,
};
use tokio_util::sync::DropGuard;

use crate::{
    previews_events::PreviewEvent,
    previews_localhost::Shared,
    previews_localhost_model::{LocalhostNews, LocalhostPort, OffReason, ports_of},
    previews_state::Previews,
};

/// Short, because a device that lost its connection notices by this.
const ALIVE: Duration = Duration::from_secs(10);
/// A machine that didn't answer may do so now.
const AGAIN: Duration = Duration::from_secs(10);

struct Follower {
    shared: Arc<Shared>,
    previews: Previews,
    events: Receiver<Arc<Event>>,
    place: Option<ShownPlace>,
    told: Option<(Vec<LocalhostPort>, Option<String>)>,
    step: Step,
    /// Nobody reads any more, so the device has no ports.
    _gone: DropGuard,
}

enum Step {
    On,
    Look,
    Wait,
    Over,
}

pub(crate) fn follow(
    web: Web,
    previews: Previews,
    shared: Arc<Shared>,
    place: Option<ShownPlace>,
) -> Sse<KeepAliveStream<impl Stream<Item = Result<Frame, Infallible>>>> {
    // Before the first look, so that nothing falls in between.
    let events = web.store.subscribe();
    web.tasks.clone().spawn(tidy(web, previews.clone(), Arc::clone(&shared)));
    let follower = Follower {
        events,
        _gone: shared.end.clone().drop_guard(),
        told: None,
        step: Step::On,
        shared,
        previews,
        place,
    };
    let news = unfold(follower, async |mut follower| {
        let news = follower.next().await?;
        Some((Ok(frame(&news)), follower))
    });
    Sse::new(news).keep_alive(KeepAlive::new().interval(ALIVE))
}

/// However it ended.
async fn tidy(web: Web, previews: Previews, shared: Arc<Shared>) {
    shared.end.cancelled().await;
    let id = shared.localhost.id;
    previews.localhosts().close(id, None);
    if web.stop.is_cancelled() {
        return;
    }
    let actor = (shared.reason() == Some(OffReason::Closed)).then_some("user");
    let told = web.store.write(move |tx| tx.publish(closed(id, actor)?)).await;
    told.unwrap_or_else(|error| tracing::warn!(%error, "can't tell that a device has no ports any more"));
}

fn closed(id: LocalhostId, actor: Option<&str>) -> Result<NewEvent> {
    let event = PreviewEvent::LocalhostClosed { id };
    NewEvent::new(format!("localhost:{id}"), actor.map(Into::into), &event)
}

impl Follower {
    /// `None` ends the stream. Before that comes `off`, unless only the hub stops.
    async fn next(&mut self) -> Option<LocalhostNews> {
        let end = self.shared.end.clone();
        loop {
            let news = match self.step {
                Step::On => {
                    self.step = Step::Look;
                    return Some(LocalhostNews::On {
                        id: self.shared.localhost.id,
                        place: self.place.take(),
                    });
                }
                Step::Look => end.run_until_cancelled(self.look()).await,
                Step::Wait => end.run_until_cancelled(self.wait()).await.map(|()| None),
                Step::Over => return None,
            };
            match news {
                Some(None) => {}
                Some(news) => return news,
                None => {
                    self.step = Step::Over;
                    return self.shared.reason().map(|reason| LocalhostNews::Off { reason });
                }
            }
        }
    }

    /// `None` if the device knows it already.
    async fn look(&mut self) -> Option<LocalhostNews> {
        self.step = Step::Wait;
        let localhost = &self.shared.localhost;
        let now = match self.previews.servers().list(localhost.machine, localhost.workspace).await {
            Ok(processes) => (ports_of(processes), None),
            Err(error) => {
                let old = self.told.as_ref().map(|(ports, _)| ports.clone());
                (old.unwrap_or_default(), Some(error.code().to_owned()))
            }
        };
        if self.told.as_ref() == Some(&now) {
            return None;
        }
        let (ports, problem) = now.clone();
        self.told = Some(now);
        Some(LocalhostNews::Ports { ports, problem })
    }

    async fn wait(&mut self) {
        let has_problem = self.told.as_ref().is_some_and(|(_, problem)| problem.is_some());
        let again = async { if has_problem { sleep(AGAIN).await } else { std::future::pending().await } };
        select! {
            () = again => {}
            () = until_changed(&mut self.events, &self.shared) => {}
        }
        self.step = Step::Look;
    }
}

async fn until_changed(events: &mut Receiver<Arc<Event>>, shared: &Shared) {
    let workspace = format!("workspace:{}", shared.localhost.workspace);
    let machine = format!("machine:{}", shared.localhost.machine);
    loop {
        match events.recv().await {
            Ok(event) => match event.kind.as_str() {
                "workspace.processes_changed" if event.topic == workspace => return,
                "machine.connected" | "machine.disconnected" if event.topic == machine => return,
                _ => {}
            },
            Err(RecvError::Lagged(_)) => return,
            Err(RecvError::Closed) => std::future::pending().await,
        }
    }
}

fn frame(news: &LocalhostNews) -> Frame {
    let (kind, data) = match news {
        LocalhostNews::On { id, place } => ("on", serde_json::json!({ "id": id, "place": place })),
        LocalhostNews::Ports { ports, problem } => {
            ("ports", serde_json::json!({ "ports": ports, "problem": problem }))
        }
        LocalhostNews::Off { reason } => ("off", serde_json::json!({ "reason": reason })),
    };
    Frame::default().event(kind).data(data.to_string())
}
