use std::{collections::VecDeque, convert::Infallible, time::Duration};

use axum::response::{
    IntoResponse,
    sse::{Event as Frame, KeepAlive, Sse},
};
use futures_util::stream::unfold;
use huxflux_kernel::{ConnectionId, OutsideRequestId, Result};
use serde_json::{Value, json};

use crate::{
    connections_a2a_error::Refusal,
    connections_a2a_http::Answer,
    connections_a2a_model::{is_settled, status},
    connections_a2a_results::{results, with_results},
    connections_follow::{Desk, NewsOf},
    connections_model::{State, Told},
    connections_queries::progress,
};

/// Less than what proxies allow a connection to be silent.
const QUIET: Duration = Duration::from_secs(20);

/// The task as it is, and then every change, until it ends or waits for someone.
pub(crate) async fn stream(desk: &Desk, news: NewsOf, me: ConnectionId, id: OutsideRequestId) -> Answer {
    let files = desk.files.clone();
    let read = desk.read(me, move |connection| {
        let now = progress(connection, me, id)?;
        let is_over = is_settled(&now);
        Ok((with_results(connection, &files, &now)?, (now.state, now.told), is_over))
    });
    let (task, last, is_over) = read.await?;
    let ready = VecDeque::from([Frame::default().data(json!({ "task": task }).to_string())]);
    let following = Following { desk: desk.clone(), me, id, news, ready, last, is_over };
    let frames = unfold(following, async |mut following| {
        let frame = following.next().await?;
        Some((Ok::<_, Infallible>(frame), following))
    });
    Ok(Sse::new(frames).keep_alive(KeepAlive::new().interval(QUIET)).into_response())
}

/// It reads only as fast as its client does.
struct Following {
    desk: Desk,
    me: ConnectionId,
    id: OutsideRequestId,
    news: NewsOf,
    ready: VecDeque<Frame>,
    /// What the client knows.
    last: (State, Told),
    is_over: bool,
}

impl Following {
    async fn next(&mut self) -> Option<Frame> {
        while self.ready.is_empty() && !self.is_over {
            let goes_on = self.news.wait().await;
            // Also when nothing more will come, because the reason can be that the key was taken back.
            if let Err(error) = self.look().await {
                let refusal = Refusal::from(error).body().to_string();
                self.ready.push_back(Frame::default().event("error").data(refusal));
                self.is_over = true;
            }
            self.is_over |= !goes_on;
        }
        self.ready.pop_front()
    }

    async fn look(&mut self) -> Result<()> {
        let (me, id, files) = (self.me, self.id, self.desk.files.clone());
        let read = self.desk.read(me, move |connection| {
            let now = progress(connection, me, id)?;
            let is_over = is_settled(&now);
            // Files only at the end, because each version would be sent again.
            let made = if now.state.has_ended() { results(connection, &files, &now)? } else { Vec::new() };
            let status = status(&now);
            Ok((status, made, now.request.agent, (now.state, now.told), is_over))
        });
        let (status, made, context, last, is_over) = read.await?;
        if last == self.last {
            return Ok(());
        }
        let mut say = |what: &str, field: &str, value: &Value| {
            let update = json!({ "taskId": id, "contextId": context, field: value });
            self.ready.push_back(Frame::default().data(json!({ what: update }).to_string()));
        };
        for artifact in &made {
            say("artifactUpdate", "artifact", artifact);
        }
        say("statusUpdate", "status", &status);
        (self.last, self.is_over) = (last, is_over);
        Ok(())
    }
}
