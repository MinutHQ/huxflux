//! Stays connected to one hub, and passes on what happens there.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::{Duration, SystemTime},
};

use reqwest::StatusCode;
use tokio::{
    sync::{Notify, watch},
    time::{Instant, sleep},
};

use crate::{
    sdk_events::{Garbled, Heard, Reader},
    sdk_following::Followed,
    sdk_http::next_piece,
    sdk_problem::{Failure, Problem},
    sdk_state::{Greeting, HubState},
    sdk_timing::Timing,
    sdk_ways::{Ask, Ways},
};

/// A hub that accepts a connection and ends it at once is a failure too.
const WORKS_AFTER: Duration = Duration::from_secs(5);
/// What only the user can change is looked at again rarely.
const FOR_THE_USER: Duration = Duration::from_mins(1);

pub(crate) struct Connection {
    pub(crate) ways: Arc<Ways>,
    followed: Mutex<Vec<Weak<Followed>>>,
    shown: Mutex<BTreeSet<String>>,
    looked_at: Mutex<BTreeSet<String>>,
    /// What to follow has changed.
    asked: Notify,
    /// Something has changed for which it is worth to try at once.
    again: Notify,
    active: watch::Sender<bool>,
    timing: Timing,
}

/// Until when everything was heard, by both clocks. One stops while the device sleeps, and the other can jump.
#[derive(Clone, Copy)]
struct Last {
    seq: u64,
    at: (Instant, SystemTime),
}

enum Ended {
    /// The user has put the app away.
    Paused,
    Lost(Failure),
    /// The hub can't say what was missed, or it couldn't be read.
    Missed,
}

impl Last {
    fn new(seq: u64) -> Self {
        Self { seq, at: (Instant::now(), SystemTime::now()) }
    }

    fn age(&self) -> Duration {
        let (at, by_date) = self.at;
        at.elapsed().max(by_date.elapsed().unwrap_or(Duration::MAX))
    }
}

impl Connection {
    pub(crate) fn new(ways: Arc<Ways>, active: watch::Sender<bool>, timing: Timing) -> Self {
        Self {
            ways,
            followed: Mutex::default(),
            shown: Mutex::default(),
            looked_at: Mutex::default(),
            asked: Notify::new(),
            again: Notify::new(),
            active,
            timing,
        }
    }

    pub(crate) fn follow(&self, followed: &Arc<Followed>) {
        let mut all = self.followed.lock().unwrap_or_else(PoisonError::into_inner);
        all.push(Arc::downgrade(followed));
        drop(all);
        self.asked.notify_one();
    }

    pub(crate) fn followed(&self) -> Vec<Arc<Followed>> {
        let mut all = self.followed.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|one| one.strong_count() > 0);
        all.iter().filter_map(Weak::upgrade).collect()
    }

    pub(crate) fn show(&self, workspaces: BTreeSet<String>) {
        *self.shown.lock().unwrap_or_else(PoisonError::into_inner) = workspaces;
        self.asked.notify_one();
    }

    pub(crate) fn looking_at(&self, agents: BTreeSet<String>) {
        *self.looked_at.lock().unwrap_or_else(PoisonError::into_inner) = agents;
        self.asked.notify_one();
    }

    /// Something that is no longer followed doesn't have to be sent any more.
    pub(crate) fn unfollow(&self) {
        self.asked.notify_one();
    }

    pub(crate) fn try_again(&self) {
        self.again.notify_one();
    }

    /// Never ends. `learned` gets what the hub says about itself after each connection.
    pub(crate) async fn keep(&self, learned: impl Fn(Greeting)) {
        let (mut last, mut failures) = (None::<Last>, 0);
        loop {
            let (way, greeting) = match self.ways.find().await {
                Ok(found) => found,
                Err(failure) => {
                    self.wait(self.state_after(failure).await, failures).await;
                    failures += 1;
                    continue;
                }
            };
            // A smaller number means that the hub was set back.
            let resumed =
                last.filter(|last| last.seq <= greeting.seq && last.age() < self.timing.resume_within);
            if resumed.is_none() {
                self.outdate();
            }
            let mut from = resumed.unwrap_or(Last::new(greeting.seq));
            self.ways.open(way);
            learned(greeting);
            let begun = Instant::now();
            let mut ended = self.hear_all(&mut from).await;
            last = Some(from);
            if matches!(ended, Ended::Paused) {
                self.followed().iter().filter(|one| !one.is_followed(false)).for_each(|one| one.uncover());
                let Some(other) = self.rest(from).await else { continue };
                ended = other;
            }
            self.followed().iter().for_each(|followed| followed.uncover());
            if begun.elapsed() >= WORKS_AFTER {
                failures = 0;
            }
            let problem = match ended {
                Ended::Missed | Ended::Paused => {
                    last = None;
                    None
                }
                Ended::Lost(failure) => Some(Problem::from(failure)),
            };
            let state = HubState::Connecting { problem };
            if failures == 0 {
                // It worked until now, so the next try can work at once.
                self.ways.close(state);
            } else {
                self.wait(state, failures).await;
            }
            failures += 1;
        }
    }

    /// Commands and files still need a way while nobody looks at the app. `None` when somebody does again.
    async fn rest(&self, from: Last) -> Option<Ended> {
        let mut active = self.active.subscribe();
        let active = async { drop(active.wait_for(|active| *active).await) };
        tokio::select! {
            () = active => None,
            () = self.again.notified() => Some(broken("The network has changed.")),
            () = self.ways.broken() => Some(broken("The connection was lost.")),
            ended = self.hear_in_background(from) => Some(ended),
        }
    }

    /// The rest goes on from where it was, so this keeps its own place.
    async fn hear_in_background(&self, mut from: Last) -> Ended {
        loop {
            let followed = self.followed_now(false);
            if followed.is_empty() {
                self.asked.notified().await;
                continue;
            }
            for followed in &followed {
                followed.cover();
            }
            let wanted = self.wanted(false);
            tokio::select! {
                ended = self.pass_on(&mut from, &wanted) => return ended,
                () = self.changed_from(&wanted, false) => {}
            }
        }
    }

    fn followed_now(&self, is_active: bool) -> Vec<Arc<Followed>> {
        let mut all = self.followed();
        all.retain(|one| one.is_followed(is_active));
        all
    }

    fn outdate(&self) {
        self.followed().iter().for_each(|followed| followed.outdate());
    }

    async fn state_after(&self, failure: Failure) -> HubState {
        let (status, problem) = match failure {
            Failure::NoAnswer(problem) => (None, problem),
            Failure::Refused(status, problem) => (Some(status), problem),
        };
        match (&*problem.code, self.ways.relay().await) {
            ("sign_in_required" | "signed_out", Some(relay)) => HubState::SignInNeeded { relay: relay.url },
            ("app_too_old", _) => HubState::AppTooOld,
            ("not_paired", _) => HubState::NotPaired,
            _ if status == Some(StatusCode::UNAUTHORIZED) => HubState::NotPaired,
            _ => HubState::Connecting { problem: Some(problem) },
        }
    }

    async fn wait(&self, state: HubState, failures: u32) {
        let wait = match &state {
            HubState::Connecting { .. } => self.timing.wait_after(failures),
            _ => self.timing.longest_wait.max(FOR_THE_USER),
        };
        self.ways.close(state);
        tokio::select! {
            () = sleep(wait) => {}
            () = self.again.notified() => {}
        }
    }

    /// Follows until the way is lost. Another stream over the same way is no reason to tell anybody.
    async fn hear_all(&self, last: &mut Last) -> Ended {
        loop {
            if let Some(ended) = self.hear(last).await {
                return ended;
            }
        }
    }

    /// Everything but what agents write comes from all of them, because it is little and most of it matters. In the
    /// background, most of it doesn't.
    fn wanted(&self, is_active: bool) -> String {
        let followed = self.followed_now(is_active);
        let chats: BTreeSet<_> = followed
            .iter()
            .filter_map(|one| Some(one.request.chat.as_ref()?.replace("agent:", "")))
            .collect();
        let list = |all: &BTreeSet<String>| all.iter().map(String::as_str).collect::<Vec<_>>().join(",");
        if !is_active {
            let topics: BTreeSet<_> = followed.iter().flat_map(|one| one.request.topics().cloned()).collect();
            // The hub knows only topics, and not the kinds of events.
            let can_say = !topics.is_empty() && topics.iter().all(|topic| !topic.contains('.'));
            let topics = if can_say { format!("&topics={}", list(&topics)) } else { String::new() };
            return format!("&chats={}{topics}", list(&chats));
        }
        let named = |name: &str, all: &Mutex<BTreeSet<String>>| {
            let all = all.lock().unwrap_or_else(PoisonError::into_inner);
            if all.is_empty() { String::new() } else { format!("&{name}={}", list(&all)) }
        };
        let (show, looking) = (named("show", &self.shown), named("looking_at", &self.looked_at));
        format!("&chats={}{show}{looking}", list(&chats))
    }

    /// Returns `None` if something else has to be followed now.
    async fn hear(&self, last: &mut Last) -> Option<Ended> {
        let wanted = self.wanted(true);
        // What is loaded from now on is at least as new as `last`, so nothing falls in between.
        self.followed().iter().for_each(|followed| followed.cover());
        let mut active = self.active.subscribe();
        let paused = async { drop(active.wait_for(|active| !*active).await) };
        tokio::select! {
            ended = self.pass_on(last, &wanted) => Some(ended),
            () = paused => Some(Ended::Paused),
            () = self.again.notified() => Some(broken("The network has changed.")),
            () = self.ways.broken() => Some(broken("The connection was lost.")),
            () = self.changed_from(&wanted, true) => None,
        }
    }

    async fn changed_from(&self, wanted: &str, is_active: bool) {
        loop {
            self.asked.notified().await;
            if self.wanted(is_active) != wanted {
                return;
            }
            self.followed_now(is_active).iter().for_each(|followed| followed.cover());
        }
    }

    async fn pass_on(&self, last: &mut Last, wanted: &str) -> Ended {
        let path = format!("/v1/events?after={}{wanted}", last.seq);
        let mut stream = match self.ways.start(Ask::get(path)).await {
            Ok(response) => response.into_body(),
            Err(failure) => return Ended::Lost(failure),
        };
        let mut reader = Reader::default();
        loop {
            let piece = match next_piece(&mut stream, self.timing.silence).await {
                Ok(Some(piece)) => piece,
                Ok(None) => {
                    return broken("It ended the connection.");
                }
                Err(failure) => return Ended::Lost(failure),
            };
            let heard = match reader.read(&piece) {
                Ok(heard) => heard,
                Err(Garbled) => return Ended::Missed,
            };
            let followed = self.followed();
            for one in heard {
                let Heard::Event(event) = one else { return Ended::Missed };
                for followed in &followed {
                    followed.hear(&event);
                }
                last.seq = last.seq.max(event.seq);
            }
            if reader.was_idle() {
                for followed in &followed {
                    followed.catch_up();
                }
            }
            last.at = (Instant::now(), SystemTime::now());
        }
    }
}

fn broken(why: &str) -> Ended {
    Ended::Lost(Failure::NoAnswer(Problem::unavailable(why)))
}
