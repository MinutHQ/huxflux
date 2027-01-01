use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use huxflux_access::{ends_visits, rights};
use huxflux_files::Files;
use huxflux_kernel::{ConnectionId, Error, ErrorKind, OutsideRequestId, Result};
use huxflux_protocol::Event;
use huxflux_web::Web;
use rusqlite::Connection;
use tokio::{
    sync::{
        Semaphore,
        broadcast::{Receiver, error::RecvError},
    },
    time::timeout,
};

use crate::{connections_model::Progress, connections_outbound::Outbound, connections_queries::progress};

/// Answers that one connection can have open at once. Each holds a place in memory until it ends.
const MOST_ANSWERS: usize = 16;
/// Apart from the others, because a client needs one for each kind of event, and they stay open.
pub(crate) const MOST_SUBSCRIPTIONS: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Held {
    /// Waits for something, or follows one request to its end.
    Answer,
    Subscription,
}

/// What serves outside agents, whichever protocol they use.
#[derive(Clone)]
pub(crate) struct Desk {
    pub(crate) web: Web,
    pub(crate) files: Files,
    pub(crate) waiting: Waiting,
    pub(crate) outbound: Outbound,
    /// Places for what loads something that a stranger named.
    pub(crate) loading: Arc<Semaphore>,
}

#[derive(Clone, Default)]
pub(crate) struct Waiting(Arc<Mutex<BTreeMap<(ConnectionId, Held), usize>>>);

/// A place among the answers that are open. Dropping it gives the place back.
pub(crate) struct Seat {
    waiting: Waiting,
    owner: (ConnectionId, Held),
}

impl Waiting {
    pub(crate) fn enter(&self, owner: ConnectionId, what: Held) -> Result<Seat> {
        let (most, owner) = match what {
            Held::Answer => (MOST_ANSWERS, (owner, what)),
            Held::Subscription => (MOST_SUBSCRIPTIONS, (owner, what)),
        };
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let open = all.entry(owner).or_default();
        if *open >= most {
            let text = format!("You have {most} open answers already. Close one first.");
            return Err(Error::new(ErrorKind::Limited, "too_many_open", text));
        }
        *open += 1;
        Ok(Seat { waiting: self.clone(), owner })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut all = self.waiting.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = all.get_mut(&self.owner) {
            *open -= 1;
            if *open == 0 {
                all.remove(&self.owner);
            }
        }
    }
}

impl Desk {
    /// Fails once the user has taken back the key, also in the middle of a longer answer.
    pub(crate) async fn read<T: Send + 'static>(
        &self,
        me: ConnectionId,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let read = self.web.store.read(move |connection| {
            rights(connection, me)?;
            work(connection)
        });
        read.await
    }

    /// How a request stands once it is settled, or after this time. Get `news` before the change that this
    /// waits for, so that nothing falls in between.
    pub(crate) async fn settled(
        &self,
        mut news: NewsOf,
        me: ConnectionId,
        id: OutsideRequestId,
        patience: Duration,
        is_settled: impl Fn(&Progress) -> bool,
    ) -> Result<Progress> {
        let mut last = self.read(me, move |connection| progress(connection, me, id)).await?;
        let settle = async {
            while !is_settled(&last) && news.wait().await {
                last = self.read(me, move |connection| progress(connection, me, id)).await?;
            }
            Ok::<_, Error>(())
        };
        if let Ok(result) = timeout(patience, settle).await {
            result?;
        }
        Ok(last)
    }
}

/// Wakes when something about one connection has changed. Read again then, because it doesn't say what.
pub(crate) struct NewsOf {
    live: Receiver<Arc<Event>>,
    stop: tokio_util::sync::CancellationToken,
    topic: String,
    _seat: Seat,
}

impl NewsOf {
    pub(crate) fn new(desk: &Desk, me: ConnectionId, what: Held) -> Result<Self> {
        Ok(Self {
            live: desk.web.store.subscribe(),
            stop: desk.web.stop.clone(),
            topic: format!("connection:{me}"),
            _seat: desk.waiting.enter(me, what)?,
        })
    }

    /// `false` if nothing more will come.
    pub(crate) async fn wait(&mut self) -> bool {
        loop {
            let heard = tokio::select! {
                () = self.stop.cancelled() => return false,
                heard = self.live.recv() => heard,
            };
            match heard {
                Ok(event) if event.topic == self.topic => return !ends_visits(&event.kind),
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => return true,
                Err(RecvError::Closed) => return false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_given_back() {
        let (waiting, me) = (Waiting::default(), ConnectionId::generate());
        let mut seats: Vec<_> = (0..MOST_ANSWERS).map(|_| waiting.enter(me, Held::Answer).unwrap()).collect();
        assert_eq!(waiting.enter(me, Held::Answer).err().unwrap().code(), "too_many_open");
        assert!(
            waiting.enter(ConnectionId::generate(), Held::Answer).is_ok(),
            "others have places of their own"
        );
        assert!(waiting.enter(me, Held::Subscription).is_ok(), "counted apart");
        seats.pop();
        assert!(waiting.enter(me, Held::Answer).is_ok());
        drop(seats);
        assert!(waiting.0.lock().unwrap().is_empty());
    }
}
