//! Asks each connected tracker one thing at a time, what someone waits for first.

use std::{sync::Arc, time::Duration};

use huxflux_kernel::{Error, Result, Service, TrackerId};
use huxflux_store::Store;
use tokio::{
    sync::broadcast::{Receiver, error::RecvError},
    task::JoinSet,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    trackers_answers::{Found, begin_comment, save},
    trackers_plan::{Plan, What, plan},
    trackers_saved::Saved,
    trackers_schedule::MINUTE_MS,
    trackers_settling::{once, outgoing, settle},
    trackers_store,
    trackers_tracker::{Answer, Tracker, TrackerError, TrackerErrorKind, Trackers},
};

/// Trackers end their own requests earlier. This only keeps a faulty one from stopping the others.
const LONGEST_REQUEST: Duration = Duration::from_mins(1);
/// These events can mean that something is to be sent or read.
const NUDGES: [&str; 3] = ["task.changed", "task.comment_added", "tracker.changed"];

#[derive(Clone)]
pub struct Queue {
    pub store: Store,
    pub trackers: Trackers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Something was sent or changed, and there may be more.
    Worked,
    /// There is nothing to do before this time, or until something happens.
    WaitUntil(Option<i64>),
}

impl Queue {
    /// Does the next thing for one connection.
    pub async fn step(&self, id: TrackerId) -> Result<Step> {
        let now_ms = self.store.clock.now().as_millisecond();
        let planned = self.store.read(move |connection| {
            let Some(saved) = trackers_store::connection(connection, id)? else { return Ok(None) };
            let plan = plan(connection, &saved, now_ms)?;
            Ok(Some((saved, plan)))
        });
        let Some((saved, plan)) = planned.await? else { return Ok(Step::WaitUntil(None)) };
        match plan {
            Plan::Wait(until) => return Ok(Step::WaitUntil(until)),
            Plan::Settle(task) => {
                let settling =
                    self.store.write(move |tx| match trackers_store::link(tx.connection(), task)? {
                        Some(link) => settle(tx, &saved, link),
                        None => Ok(()),
                    });
                settling.await?;
            }
            Plan::Ask(what) => self.exchange(saved, *what).await?,
        }
        Ok(Step::Worked)
    }

    async fn exchange(&self, saved: Saved, what: What) -> Result<()> {
        let tracker = self.trackers.find(&saved.tracker)?;
        if let What::Comment(link, comment) = &what {
            let (link, id) = (link.clone(), comment.id);
            if !self.store.write(move |tx| begin_comment(tx, &link, id)).await? {
                return Ok(());
            }
        }
        let answer = timeout(LONGEST_REQUEST, ask(tracker, &saved, &what)).await.unwrap_or_else(|_| {
            let message = "The issue tracker took too long to answer.".into();
            Answer { result: Err(TrackerError { kind: TrackerErrorKind::Unavailable, message }), used: None }
        });
        self.store.write(move |tx| save(tx, &saved, &what, answer)).await
    }

    /// One step for each connection, so that a slow one holds up the others only once.
    async fn step_all(&self) -> Result<Step> {
        let connections = self.store.read(trackers_store::connections).await?;
        let mut steps = JoinSet::new();
        for saved in connections {
            let queue = self.clone();
            steps.spawn(async move { queue.step(saved.id).await });
        }
        let (mut has_worked, mut wake) = (false, None::<i64>);
        while let Some(step) = steps.join_next().await {
            match step.map_err(Error::internal)?? {
                Step::Worked => has_worked = true,
                Step::WaitUntil(until) => wake = [wake, until].into_iter().flatten().min(),
            }
        }
        Ok(if has_worked { Step::Worked } else { Step::WaitUntil(wake) })
    }
}

async fn ask(tracker: &dyn Tracker, saved: &Saved, what: &What) -> Answer<Found> {
    let access = &saved.access;
    let id = |link: &crate::trackers_saved::Link| link.issue.clone().unwrap_or_else(|| link.key.clone());
    match what {
        What::Person => tracker.person(access).await.map(Found::Person),
        What::Issues(links) => {
            let ids: Vec<_> = links.iter().map(id).collect();
            tracker.issues(access, &ids).await.map(Found::Issues)
        }
        What::Comments(link) => tracker.comments(access, &id(link)).await.map(Found::Comments),
        What::Move(link, to) => tracker.move_issue(access, &id(link), to).await.map(Found::Moved),
        What::Comment(link, comment) => {
            let (once, text) = (once(comment.id), outgoing(comment));
            tracker.comment(access, &id(link), &once, &text).await.map(Found::Commented)
        }
        What::Matching(search) => {
            let (within, page) = (search.changed_within_ms, search.page.as_deref());
            tracker.matching(access, &saved.settings.filters, within, page).await.map(Found::Matching)
        }
    }
}

async fn nudge(events: &mut Receiver<Arc<huxflux_protocol::Event>>) {
    loop {
        match events.recv().await {
            Ok(event) if !NUDGES.contains(&event.kind.as_str()) => {}
            // Some were missed, so one of them may have mattered.
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            Err(RecvError::Closed) => return std::future::pending().await,
        }
    }
}

/// Keeps tasks and issues in step. Does nothing before the user connects a tracker.
pub struct TrackersService(pub Queue);

#[async_trait::async_trait]
impl Service for TrackersService {
    fn name(&self) -> &'static str {
        "trackers"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let queue = self.0;
        let mut events = queue.store.subscribe();
        loop {
            let result = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                result = queue.step_all() => result,
            };
            let until = match result {
                Ok(Step::Worked) => continue,
                Ok(Step::WaitUntil(until)) => until,
                Err(error) => {
                    tracing::error!("asking an issue tracker failed: {error}");
                    Some(queue.store.clock.now().as_millisecond() + MINUTE_MS)
                }
            };
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = nudge(&mut events) => {}
                () = wait(&queue.store, until) => {}
            }
        }
    }
}

async fn wait(store: &Store, until_ms: Option<i64>) {
    let Some(until_ms) = until_ms else { return std::future::pending().await };
    let left = until_ms - store.clock.now().as_millisecond();
    sleep(Duration::from_millis(u64::try_from(left).unwrap_or(0))).await;
}
