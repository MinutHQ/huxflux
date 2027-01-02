use std::{
    collections::{HashSet, VecDeque},
    convert::Infallible,
    fmt::Display,
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use axum::{
    Extension,
    extract::State,
    http::HeaderMap,
    response::sse::{Event as Frame, KeepAlive, Sse},
};
use futures_util::{Stream, stream::unfold};
use huxflux_access::{CLIENT_REMOVED, clients};
use huxflux_kernel::{Error, Result};
use huxflux_notifications::Lookers;
use huxflux_protocol::Event;
use huxflux_store::{Replay, Store, current_seq};
use huxflux_web::{Failed, Query, Sender, Web};
use huxflux_workspaces::Viewers;
use serde::Deserialize;
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio_util::sync::CancellationToken;
use utoipa_axum::{router::OpenApiRouter, routes};

/// Events read from the database at once.
const PAGE: u32 = 500;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(follow))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Follow {
    /// The last event you have, or the `seq` of what you loaded. Without it, only new events are sent.
    after: Option<u64>,
    /// Separated by commas: `agent` for all agents, or `agent:agt_…` for one. Without it, everything.
    topics: Option<String>,
    /// Only these agents are followed word by word, separated by commas. Of others, every event but `entry.…` comes.
    /// Empty for none. Without it, all are.
    chats: Option<String>,
    /// Workspaces whose changed files are kept up to date as long as you follow, separated by commas.
    show: Option<String>,
    /// Agents whose chats the user has in front of them now, separated by commas. As long as you follow, no device is
    /// notified about them, also not later. Leave it out when your window is in the background or nobody uses it.
    looking_at: Option<String>,
}

/// Follow what happens, as Server-Sent Events.
///
/// Reconnect with the last `id`. After `reset`, load your data again and follow from its `seq`.
#[utoipa::path(get, path = "/v1/events", tag = "events", params(Follow),
    responses((status = 200, body = Event, content_type = "text/event-stream")))]
async fn follow(
    State(web): State<Web>,
    Extension(sender): Extension<Sender>,
    Extension(viewers): Extension<Viewers>,
    Extension(lookers): Extension<Lookers>,
    Query(query): Query<Follow>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<Frame, Infallible>>>, Failed> {
    // Browsers send this themselves when they reconnect, and it is newer than what is in the address.
    let resumed = headers.get("last-event-id").and_then(|id| id.to_str().ok()?.parse().ok());
    let shown = query.show.as_deref().map(ids::<Vec<_>, _>).transpose()?.unwrap_or_default();
    let looked_at = query.looking_at.as_deref().map(ids).transpose()?.unwrap_or_default();
    let topics = Topics::parse(query.topics.as_deref(), query.chats.as_deref())?;
    let open = (viewers.show(&web, shown).await?, lookers.look(looked_at));
    let follower = Follower::start(web, sender, resumed.or(query.after), topics).await?;
    let frames = unfold((follower, open), async |(mut follower, open)| {
        Some((Ok(follower.next().await?), (follower, open)))
    });
    Ok(Sse::new(frames).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

fn ids<All: FromIterator<Id>, Id: FromStr<Err: Display>>(text: &str) -> Result<All> {
    text.split(',')
        .map(|id| id.trim().parse().map_err(|error| Error::invalid("invalid_id", format!("{error}"))))
        .collect()
}

/// What a follower wants to hear. `None` is everything.
#[derive(Default)]
struct Topics {
    topics: Option<HashSet<String>>,
    /// The topics of agents whose entries matter.
    chats: Option<HashSet<String>>,
}

impl Topics {
    fn parse(topics: Option<&str>, chats: Option<&str>) -> Result<Self> {
        let split = |text: &str| -> HashSet<String> {
            text.split(',').map(|topic| topic.trim().to_owned()).collect()
        };
        let topics = topics.map(split);
        if topics.as_ref().is_some_and(|topics| topics.contains("")) {
            return Err(Error::invalid("invalid_topics", "Separate the topics with commas."));
        }
        let chats = chats.map(|chats| split(chats).iter().map(|id| format!("agent:{id}")).collect());
        Ok(Self { topics, chats })
    }

    fn include(&self, Event { topic, kind, .. }: &Event) -> bool {
        let about = topic.split(':').next().unwrap_or(topic);
        self.topics.as_ref().is_none_or(|topics| topics.contains(topic) || topics.contains(about))
            && (!kind.starts_with("entry.") || self.chats.as_ref().is_none_or(|chats| chats.contains(topic)))
    }
}

struct Follower {
    store: Store,
    live: Receiver<Arc<Event>>,
    stop: CancellationToken,
    topics: Topics,
    /// The topic about this client itself.
    own_topic: String,
    seen: u64,
    /// Read from the database, because `live` doesn't have them.
    missed: VecDeque<Event>,
    is_behind: bool,
    has_ended: bool,
}

impl Follower {
    async fn start(web: Web, sender: Sender, after: Option<u64>, topics: Topics) -> Result<Self> {
        // Before reading, so that nothing falls in between.
        let live = web.store.subscribe();
        let Sender(client) = sender;
        let own_topic = format!("client:{client}");
        let (newest, is_known) = web
            .store
            .read(move |connection| {
                let is_known = clients(connection)?.iter().any(|known| known.id.to_string() == client);
                Ok((current_seq(connection)?, is_known))
            })
            .await?;
        Ok(Self {
            store: web.store,
            live,
            stop: web.stop,
            topics,
            own_topic,
            seen: after.unwrap_or(newest),
            missed: VecDeque::new(),
            is_behind: after.is_some(),
            has_ended: !is_known,
        })
    }

    /// `None` ends the stream. The client then connects again.
    async fn next(&mut self) -> Option<Frame> {
        while !self.has_ended && !self.stop.is_cancelled() {
            if self.missed.is_empty() && self.is_behind {
                match self.store.events_after(self.seen, PAGE).await {
                    Ok(Replay::Events(events)) => {
                        if events.is_empty() {
                            self.is_behind = false;
                            // The client knows then that it has missed nothing.
                            return Some(Frame::default().comment(""));
                        }
                        self.missed = events.into();
                    }
                    Ok(Replay::Reset) => {
                        self.has_ended = true;
                        return Some(Frame::default().event("reset").data("{}"));
                    }
                    Err(error) => {
                        tracing::error!("reading events failed: {error}");
                        return None;
                    }
                }
                continue;
            }
            let frame = if let Some(event) = self.missed.pop_front() {
                self.pass(&event)
            } else {
                tokio::select! {
                    () = self.stop.cancelled() => return None,
                    event = self.live.recv() => match event {
                        Ok(event) => self.pass(&event),
                        Err(RecvError::Lagged(_)) => {
                            self.is_behind = true;
                            None
                        }
                        Err(RecvError::Closed) => return None,
                    },
                }
            };
            if frame.is_some() {
                return frame;
            }
        }
        None
    }

    fn pass(&mut self, event: &Event) -> Option<Frame> {
        // Read from the database already, before it arrived here.
        if event.seq <= self.seen {
            return None;
        }
        self.seen = event.seq;
        self.has_ended = event.kind == CLIENT_REMOVED && event.topic == self.own_topic;
        if self.has_ended || !self.topics.include(event) {
            return None;
        }
        let frame = Frame::default().id(event.seq.to_string()).event(&event.kind);
        frame.json_data(event).inspect_err(|error| tracing::error!("an event was not sent: {error}")).ok()
    }
}

#[cfg(test)]
mod tests {
    use huxflux_access::add_client;
    use huxflux_kernel::Supervisor;
    use huxflux_policy::Caller;
    use huxflux_store::NewEvent;
    use serde_json::Value;

    use super::*;

    #[test]
    fn topics_select_all_of_a_kind_or_one() {
        let include = |topics: Option<&str>, chats: Option<&str>, kind: &str| {
            let event = Event {
                seq: 1,
                at_ms: 0,
                topic: "agent:agt_1".into(),
                kind: kind.into(),
                actor: None,
                data: Value::Null,
            };
            Topics::parse(topics, chats).unwrap().include(&event)
        };
        for (topics, expected) in [
            (None, true),
            (Some("agent"), true),
            (Some("machine, agent:agt_1"), true),
            (Some("agent:agt_2"), false),
            (Some("agents"), false),
            (Some("machine"), false),
        ] {
            assert_eq!(include(topics, None, "entry.text"), expected, "{topics:?}");
        }
        for (chats, expected) in [("agt_2, agt_1", true), ("agt_2", false), ("", false)] {
            assert_eq!(include(None, Some(chats), "entry.text"), expected, "{chats}");
            assert!(include(None, Some(chats), "turn.changed"), "{chats}");
            assert!(!include(Some("machine"), Some(chats), "entry.text"), "{chats}");
        }
        assert!(Topics::parse(Some(""), None).is_err());
        assert!(Topics::parse(Some("agent,"), None).is_err());
    }

    /// More than the live queue and a page hold, so it has to use the database, and then go back.
    #[tokio::test]
    async fn a_slow_client_misses_nothing() {
        const MANY: u64 = 5000;
        let folder = tempfile::tempdir().unwrap();
        let migrations = [huxflux_web::MIGRATIONS, huxflux_access::MIGRATIONS].concat();
        let (store, service) = Store::open(&folder.path().join("hub.db"), &migrations).unwrap();
        tokio::spawn(Supervisor::new(Duration::from_secs(1)).with(service).run(std::future::pending()));
        let publish = |count: u64| {
            store.write(move |tx| {
                let event =
                    || NewEvent { topic: "a:1".into(), kind: "a".into(), actor: None, data: Value::Null };
                (0..count).try_for_each(|_| tx.publish(event()))
            })
        };
        let (id, _) = store.write(|tx| add_client(tx, Caller::User, "app")).await.unwrap();
        let start = async |after| {
            Follower::start(Web::new(store.clone()), Sender(id.to_string()), after, Topics::default())
                .await
                .unwrap()
        };
        let read = async |follower: &mut Follower, up_to: u64| {
            for expected in follower.seen + 1..=up_to {
                let frame = tokio::time::timeout(Duration::from_secs(5), follower.next()).await;
                assert!(frame.unwrap().is_some());
                assert_eq!(follower.seen, expected);
            }
        };

        let mut slow = start(None).await;
        let first = slow.seen;
        publish(MANY).await.unwrap();
        read(&mut slow, first + MANY).await;
        publish(1).await.unwrap();
        read(&mut slow, first + MANY + 1).await;
        read(&mut start(Some(first)).await, first + MANY + 1).await;
    }
}
