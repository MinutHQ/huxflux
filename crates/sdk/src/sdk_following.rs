//! One request of the API that is kept up to date for as long as an app shows it.

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use tokio::{
    sync::{Mutex as Turn, Notify},
    time::{Instant, sleep, sleep_until},
};

use crate::{
    sdk_contents::{Contents, Meaning, Pending, Update},
    sdk_copies::Sealed,
    sdk_events::Event,
    sdk_problem::{Failure, Problem, Result},
    sdk_request::{DOING, PAGE, Request, Snapshot, ask, position},
    sdk_timing::Timing,
    sdk_ways::Ways,
};

/// A chat that grows by more than this is loaded again from its end, so it can't fill the memory.
const MOST_NEW: usize = 1000;
/// Events that wait for an answer on its way. With more, it is loaded again.
const MOST_WAITING: usize = 2000;

pub(crate) struct Followed {
    pub(crate) request: Request,
    /// Goes on while nobody sees the app.
    in_background: bool,
    now: Mutex<Now>,
    /// Something for the app.
    news: Notify,
    /// Something to load.
    load: Notify,
    /// Only one request of it at a time.
    turn: Turn<()>,
    timing: Timing,
}

#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "each can be true without the others")]
struct Now {
    contents: Option<Contents>,
    /// Up to which event `contents` is complete.
    seq: u64,
    /// Whether what is missing comes as events.
    is_covered: bool,
    is_outdated: bool,
    is_fresh: bool,
    /// Only events are missing. After them, it is fresh again.
    was_fresh: bool,
    is_loading: bool,
    /// What came while it was being loaded.
    waiting: Vec<Event>,
    /// The newest event that makes another request necessary.
    heard: u64,
    /// How many entries of a chat the user wants to see.
    wanted: usize,
    pending: Pending,
    /// Made for an app that didn't wait for it.
    ready: Option<Update>,
    given_at: Option<Instant>,
    is_unsaved: bool,
}

impl Now {
    fn becomes_fresh(&mut self, is_fresh: bool) {
        if self.is_fresh != is_fresh {
            self.is_fresh = is_fresh;
            self.pending.state();
        }
    }
}

impl Followed {
    pub(crate) fn new(request: Request, in_background: bool, timing: Timing) -> Self {
        let now = Now { is_outdated: true, wanted: PAGE, ..Now::default() };
        Self {
            request,
            in_background,
            now: Mutex::new(now),
            news: Notify::new(),
            load: Notify::new(),
            turn: Turn::default(),
            timing,
        }
    }

    pub(crate) fn is_followed(&self, is_active: bool) -> bool {
        is_active || self.in_background
    }

    /// A panic in the middle leaves something that the next load puts right.
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on, every event about it arrives here.
    pub(crate) fn cover(&self) {
        self.now().is_covered = true;
        self.load.notify_one();
    }

    /// Something may have been missed.
    pub(crate) fn outdate(&self) {
        let mut now = self.now();
        now.is_outdated = true;
        now.becomes_fresh(false);
        drop(now);
        self.load.notify_one();
        self.news.notify_one();
    }

    /// No events come from now on.
    pub(crate) fn uncover(&self) {
        let mut now = self.now();
        now.is_covered = false;
        now.was_fresh |= now.is_fresh;
        now.becomes_fresh(false);
        drop(now);
        self.news.notify_one();
    }

    /// Everything that was missed has arrived.
    pub(crate) fn catch_up(&self) {
        let mut now = self.now();
        if now.is_covered && now.was_fresh && !now.is_outdated && !now.is_loading {
            now.was_fresh = false;
            now.becomes_fresh(true);
            self.news.notify_one();
        }
    }

    pub(crate) fn hear(&self, event: &Event) {
        let mut now = self.now();
        if !self.request.is_changed_by(event) || !now.is_covered || (event.seq <= now.seq && !now.is_outdated)
        {
            return;
        }
        if self.request.is_loaded_after(event) {
            now.heard = event.seq;
            if !now.is_loading {
                now.is_outdated = true;
                self.load.notify_one();
            }
        } else if now.is_loading || now.is_outdated {
            if now.waiting.len() < MOST_WAITING {
                now.waiting.push(event.clone());
            } else {
                now.heard = event.seq;
            }
        } else {
            self.apply(&mut now, event);
        }
    }

    fn apply(&self, now: &mut Now, event: &Event) {
        let Now { contents: Some(contents), pending, .. } = now else { return };
        let meaning = if event.kind.starts_with("entry.") {
            contents.hear(event, pending)
        } else {
            if event.kind == DOING {
                contents.hear_doing(event, pending);
            }
            Meaning::Done
        };
        pending.state();
        let is_long = contents.items().len() > now.wanted + MOST_NEW;
        (now.seq, now.is_unsaved) = (event.seq, true);
        if meaning == Meaning::Load || is_long {
            (now.heard, now.is_outdated) = (event.seq, true);
            self.load.notify_one();
        }
        self.news.notify_one();
    }

    /// Shows the copy first, and then loads it whenever that is needed.
    pub(crate) async fn keep(&self, ways: &Ways, copies: &Sealed) {
        self.restore(copies).await;
        let (mut failures, mut last) = (0, None::<Duration>);
        loop {
            let is_needed = {
                let now = self.now();
                now.is_covered && now.is_outdated
            };
            if !is_needed {
                self.load.notified().await;
                continue;
            }
            if let Some(last) = last {
                // Not more than half of the time, however slow the connection is.
                sleep(self.timing.together.max(last)).await;
            }
            // While there is no connection, there is nothing to try.
            ways.opened().await;
            let begun = Instant::now();
            let problem = match self.load_now(ways).await {
                Ok(()) => None,
                Err(failure) if failure.can_pass() => {
                    sleep(self.timing.wait_after(failures)).await;
                    failures += 1;
                    continue;
                }
                Err(failure) => Some(Problem::from(failure)),
            };
            (failures, last) = (0, Some(begun.elapsed()));
            if let Some(problem) = problem {
                let mut now = self.now();
                // It is tried again when something happens.
                (now.is_outdated, now.is_loading) = (false, false);
                now.pending.refuse(problem);
                drop(now);
                self.news.notify_one();
            }
        }
    }

    async fn load_now(&self, ways: &Ways) -> Result<(), Failure> {
        let _turn = self.turn.lock().await;
        let wanted = {
            let mut now = self.now();
            (now.is_outdated, now.is_loading, now.was_fresh) = (false, true, false);
            now.waiting.clear();
            now.wanted
        };
        let loaded = self.request.fetch(ways, wanted).await;
        let mut now = self.now();
        now.is_loading = false;
        let Snapshot { seq, data } = match loaded {
            Ok(loaded) => loaded,
            Err(failure) => {
                now.is_outdated = true;
                return Err(failure);
            }
        };
        let waiting = std::mem::take(&mut now.waiting);
        let Now { contents, pending, .. } = &mut *now;
        if let Some(contents) = contents {
            contents.replace(data, pending);
        } else {
            *contents = Some(Contents::new(data));
            pending.everything();
        }
        if now.is_covered {
            now.becomes_fresh(true);
        } else {
            now.was_fresh = true;
        }
        if self.request.chat.is_some() && now.seq != seq {
            now.pending.state();
        }
        (now.seq, now.is_unsaved) = (seq, true);
        for event in waiting.iter().filter(|event| event.seq > seq) {
            self.apply(&mut now, event);
        }
        // Something happened after the hub had answered.
        now.is_outdated |= now.heard > seq;
        drop(now);
        self.news.notify_one();
        Ok(())
    }

    /// Returns whether there can be even older ones.
    pub(crate) async fn load_older(&self, ways: &Ways) -> Result<bool> {
        if self.request.chat.is_none() {
            return Ok(false);
        }
        let _turn = self.turn.lock().await;
        let last = self.now().contents.as_ref().and_then(|all| position(&all.items().last()?.1));
        let Some(last) = last else { return Ok(false) };
        let older = ask(ways, self.request.page(Some(last))).await?.data;
        let mut now = self.now();
        let Now { contents: Some(contents), pending, .. } = &mut *now else { return Ok(false) };
        let is_full = older.as_array().is_some_and(|older| older.len() >= PAGE);
        let new = contents.add_older(older, pending);
        now.wanted += new;
        drop(now);
        self.news.notify_one();
        Ok(is_full)
    }

    /// The next update, as soon as there is one and the app has had time for the last. Stays ready until it is taken.
    pub(crate) async fn prepare(&self) {
        loop {
            let news = self.news.notified();
            let at = {
                let now = self.now();
                if now.ready.is_some() {
                    return;
                }
                let is_something =
                    now.pending.is_refused() || (now.contents.is_some() && !now.pending.is_empty());
                is_something.then(|| now.given_at.map(|at| at + self.timing.between_updates))
            };
            match at {
                None => news.await,
                Some(at) => {
                    sleep_until(at.unwrap_or_else(Instant::now)).await;
                    let mut now = self.now();
                    let (is_fresh, seq) = (now.is_fresh, now.seq);
                    let Now { contents, pending, ready, given_at, .. } = &mut *now;
                    let refused = pending.take_refused().map(Update::Refused);
                    *ready = refused.or_else(|| Some(pending.take(contents.as_ref()?, is_fresh, seq)));
                    *given_at = Some(Instant::now());
                }
            }
        }
    }

    pub(crate) fn take(&self) -> Option<Update> {
        self.now().ready.take()
    }

    async fn restore(&self, copies: &Sealed) {
        if self.now().contents.is_some() {
            return;
        }
        let Some(copy) = copies.read(self.request.path.clone()).await else { return };
        // From an older version of the SDK, perhaps.
        let Ok(Snapshot { seq, data }) = serde_json::from_slice(&copy) else { return };
        let mut now = self.now();
        if now.contents.is_none() {
            now.seq = seq;
            now.contents = Some(Contents::new(data));
            now.pending.everything();
            drop(now);
            self.news.notify_one();
        }
    }

    /// Keeps what it has now for the next time. Without room on the disk, there is only no copy.
    pub(crate) async fn save(&self, copies: &Sealed) {
        let copy = {
            let mut now = self.now();
            if !now.is_unsaved {
                return;
            }
            now.is_unsaved = false;
            let Some(json) = now.contents.as_ref().map(Contents::to_json) else { return };
            (now.seq, json)
        };
        let text = format!(r#"{{"seq":{},"data":{}}}"#, copy.0, copy.1).into_bytes();
        if let Err(problem) = copies.write(self.request.path.clone(), text).await {
            tracing::warn!("{problem}");
        }
    }
}
