//! One queue for each code host. It asks one thing at a time, what the user waits for first.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use huxflux_kernel::{Limit, Result, Service, Used, wait_after};
use huxflux_store::{NewEvent, Store, Tx};
use rusqlite::Connection;
use tokio::{
    sync::broadcast::{Receiver, error::RecvError},
    task::{AbortHandle, JoinSet},
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::{
    pulls_answers::{changed, detailed, found_repository, next_time, publish},
    pulls_code_hosts::CodeHosts,
    pulls_events::PullEvent,
    pulls_host::{
        Answer, Changes, CodeHost, Description, Details, FoundRepository, HostError, HostErrorKind, Request,
    },
    pulls_merged::AfterMerge,
    pulls_model::{Trouble, Wanted},
    pulls_reactions::follow_all,
    pulls_schedule::{HOUR_MS, MINUTE_MS, SECOND_MS},
    pulls_store::{self, Account, Place},
};

/// Hosts end their own requests earlier. This only keeps a faulty one from stopping its queue.
const LONGEST_REQUEST: Duration = Duration::from_mins(2);
/// These events can mean that something is to be asked earlier than planned.
const NUDGES: [&str; 4] = ["workspace.published", "pull.linked", "pull.asked", "code_host.changed"];

/// Asks one code host.
pub struct Queue {
    store: Store,
    host: Arc<dyn CodeHost>,
    after_merge: Option<AfterMerge>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A request was sent, and its answer is saved.
    Asked,
    /// There is nothing to ask before this time, or until something happens.
    WaitUntil(Option<i64>),
}

#[derive(Debug)]
struct Job {
    place: Place,
    what: What,
    is_asked: bool,
}

#[derive(Debug)]
enum What {
    Repository,
    Changes,
    Details(Vec<u64>),
}

enum Found {
    Repository(FoundRepository),
    Changes(Changes),
    Details(Vec<Details>),
}

impl Job {
    fn request(&self) -> Request {
        match self.what {
            What::Repository => Request::Repository,
            What::Changes => Request::Changes,
            What::Details(_) => Request::Details,
        }
    }
}

impl Queue {
    pub fn new(store: Store, host: Arc<dyn CodeHost>) -> Self {
        Self { store, host, after_merge: None }
    }

    /// What else happens when it hears that a merge of the user is done.
    #[must_use]
    pub fn with_after_merge(self, after_merge: Option<AfterMerge>) -> Self {
        Self { after_merge, ..self }
    }

    /// Sends the next request, if it is time for one.
    pub async fn step(&self) -> Result<Step> {
        let (host, now_ms) = (Arc::clone(&self.host), self.store.clock.now().as_millisecond());
        let job = match self.store.read(move |connection| plan(connection, &*host, now_ms)).await? {
            Ok(job) => job,
            Err(until) => return Ok(Step::WaitUntil(until)),
        };
        let answer = timeout(LONGEST_REQUEST, self.ask(&job)).await.unwrap_or_else(|_| {
            let message = "The code host took too long to answer.".into();
            Answer { result: Err(HostError { kind: HostErrorKind::Unavailable, message }), used: None }
        });
        let host = self.host.describe();
        let (limit, after) = (self.host.limit_of(job.request()), self.after_merge);
        self.store.write(move |tx| save(tx, &host, limit, &job, answer, after)).await?;
        Ok(Step::Asked)
    }

    async fn ask(&self, job: &Job) -> Answer<Found> {
        let (host, name) = (&self.host, &job.place.name);
        match &job.what {
            What::Repository => host.repository(name).await.map(Found::Repository),
            What::Changes => host.changes(name, job.place.cursor.as_deref()).await.map(Found::Changes),
            What::Details(numbers) => host.details(name, numbers).await.map(Found::Details),
        }
    }

    async fn run(self) {
        let mut events = self.store.subscribe();
        loop {
            let until = match self.step().await {
                Ok(Step::Asked) => continue,
                Ok(Step::WaitUntil(until)) => until,
                Err(error) => {
                    tracing::error!("asking a code host failed: {error}");
                    Some(self.store.clock.now().as_millisecond() + MINUTE_MS)
                }
            };
            tokio::select! {
                () = nudge(&mut events) => {}
                () = self.wait(until) => {}
            }
        }
    }

    async fn wait(&self, until_ms: Option<i64>) {
        match until_ms {
            Some(until_ms) => self.store.clock.until(until_ms).await,
            None => std::future::pending().await,
        }
    }
}

impl<T> Answer<T> {
    fn map<U>(self, change: impl FnOnce(T) -> U) -> Answer<U> {
        Answer { result: self.result.map(change), used: self.used }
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

/// The next request, or when there can be one.
fn plan(connection: &Connection, host: &dyn CodeHost, now_ms: i64) -> Result<Result<Job, Option<i64>>> {
    let id = host.describe().id;
    let account = pulls_store::account(connection, &id)?;
    if account.wait_until_ms > now_ms {
        return Ok(Err(Some(account.wait_until_ms)));
    }
    let free_at_ms = |request| -> Result<i64> {
        let limit = pulls_store::limit(connection, &id, host.limit_of(request))?;
        Ok(limit.map_or(now_ms, |limit| limit.free_at_ms(now_ms)))
    };
    let mut wake = None;
    let mut wait = |until: i64| wake = Some(wake.map_or(until, |wake: i64| wake.min(until)));

    let wanted = pulls_store::wanted(connection, &id)?;
    let mut seen = Vec::new();
    for (repository, _, is_asked) in &wanted {
        if seen.contains(&repository) {
            continue;
        }
        seen.push(repository);
        let place = pulls_store::place(connection, &id, repository)?;
        let place = place.unwrap_or_else(|| Place { name: repository.clone(), ..Place::default() });
        let at_ms = if *is_asked { now_ms } else { place.wait_until_ms.max(free_at_ms(Request::Details)?) };
        if at_ms > now_ms {
            wait(at_ms);
            continue;
        }
        let together = wanted.iter().filter(|(other, ..)| other == repository);
        let numbers = together.map(|(_, number, _)| *number).take(host.details_at_once()).collect();
        return Ok(Ok(Job { place, what: What::Details(numbers), is_asked: *is_asked }));
    }
    for place in pulls_store::places_to_read(connection, &id)? {
        let what = if place.current.is_none() { What::Repository } else { What::Changes };
        let due_at_ms = place.next_at_ms.unwrap_or(now_ms).max(place.wait_until_ms);
        let job = Job { is_asked: place.is_asked, place, what };
        let at_ms = if job.is_asked { due_at_ms } else { due_at_ms.max(free_at_ms(job.request())?) };
        if at_ms <= now_ms {
            return Ok(Ok(job));
        }
        wait(at_ms);
    }
    Ok(Err(wake))
}

fn save(
    tx: &mut Tx<'_>,
    host: &Description,
    limit: &str,
    job: &Job,
    answer: Answer<Found>,
    after: Option<AfterMerge>,
) -> Result<()> {
    if let Some(used) = answer.used {
        save_limit(tx, &host.id, limit, used, !job.is_asked)?;
    }
    let before = state(tx, &host.id)?;
    match answer.result {
        Ok(found) => {
            pulls_store::save_account(tx.connection(), &host.id, &Account::default())?;
            save_found(tx, host, job, found, after)?;
        }
        Err(error) => save_failure(tx, &host.id, job, &error)?,
    }
    let now = state(tx, &host.id)?;
    if now == before {
        return Ok(());
    }
    let (Account { problem, wait_until_ms, .. }, is_checking) = now;
    let waits_until_ms = Some(wait_until_ms).filter(|until| *until > 0);
    let event = PullEvent::HostChanged { problem, waits_until_ms, is_checking };
    tx.publish(NewEvent::new(format!("code-host:{}", host.id), None, &event)?)
}

fn state(tx: &Tx<'_>, host: &str) -> Result<(Account, bool)> {
    Ok((pulls_store::account(tx.connection(), host)?, pulls_store::is_checking(tx.connection(), host)?))
}

pub(crate) fn save_limit(tx: &Tx<'_>, host: &str, name: &str, used: Used, is_background: bool) -> Result<()> {
    let before = pulls_store::limit(tx.connection(), host, name)?;
    let limit = Limit::after(before, used, is_background, tx.now().as_millisecond());
    pulls_store::save_limit(tx.connection(), host, name, &limit)
}

fn save_found(
    tx: &mut Tx<'_>,
    host: &Description,
    job: &Job,
    found: Found,
    after: Option<AfterMerge>,
) -> Result<()> {
    let name = &job.place.name;
    // It may have changed while the request was on its way.
    let mut place = pulls_store::place(tx.connection(), &host.id, name)?.unwrap_or(job.place.clone());
    (place.failures, place.wait_until_ms, place.problem, place.is_asked) = (0, 0, None, false);
    let is_same = place.revision == job.place.revision;
    match found {
        Found::Repository(found) => return found_repository(tx, &host.id, place, found),
        Found::Changes(changes) => {
            changed(tx, &host.id, &job.place, &changes, after)?;
            place.read_at_ms = tx.now().as_millisecond();
            if is_same {
                place.cursor = Some(changes.cursor);
            }
        }
        Found::Details(details) => {
            let What::Details(numbers) = &job.what else { return Ok(()) };
            detailed(tx, host, name, numbers, &details, after)?;
        }
    }
    // Without a cursor the list is needed as soon as possible, whatever else was read meanwhile.
    if is_same && place.current.is_some() && place.cursor.is_some() {
        place.next_at_ms = next_time(tx, &host.id, name, place.read_at_ms)?;
    }
    pulls_store::save_place(tx.connection(), &host.id, &place)
}

fn save_failure(tx: &mut Tx<'_>, host: &str, job: &Job, error: &HostError) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    let trouble = Trouble::from(error);
    let failures = pulls_store::account(tx.connection(), host)?.failures + 1;
    let after = |first_ms, longest_ms| now_ms + wait_after(failures, first_ms, longest_ms);
    let name = &job.place.name;
    let mut place = pulls_store::place(tx.connection(), host, name)?.unwrap_or(job.place.clone());
    let is_same = place.revision == job.place.revision;
    place.is_asked = false;
    match error.kind {
        HostErrorKind::RateLimited { until_ms } => {
            let until_ms = until_ms.filter(|until| *until > now_ms);
            let until_ms = until_ms.unwrap_or_else(|| after(MINUTE_MS, HOUR_MS));
            set_problem(tx, host, until_ms, failures, trouble.clone())?;
        }
        HostErrorKind::NotSignedIn => {
            set_problem(tx, host, after(MINUTE_MS, HOUR_MS / 2), failures, trouble.clone())?;
        }
        HostErrorKind::Unavailable => {
            set_problem(tx, host, after(5 * SECOND_MS, 10 * MINUTE_MS), failures, trouble.clone())?;
            place.failures += 1;
            // One repository can fail while the others work, such as a very large one.
            place.wait_until_ms = now_ms + wait_after(place.failures, 10 * SECOND_MS, HOUR_MS / 2);
        }
        HostErrorKind::NotFound
        | HostErrorKind::NotAllowed
        | HostErrorKind::Unsupported
        | HostErrorKind::Conflict
        | HostErrorKind::Outdated => {
            pulls_store::save_account(tx.connection(), host, &Account::default())?;
            place.failures += 1;
            place.problem = Some(trouble.clone());
            place.wait_until_ms = now_ms + wait_after(place.failures, HOUR_MS, 24 * HOUR_MS);
        }
    }
    if is_same {
        pulls_store::save_place(tx.connection(), host, &place)?;
    }
    if let What::Details(numbers) = &job.what {
        for mut pull in pulls_store::pulls_in(tx.connection(), host, name)? {
            if numbers.contains(&pull.number) && pull.wanted == Wanted::ByUser {
                // It is tried again, but no longer before everything else.
                pull.wanted = Wanted::InBackground;
                pull.problem = Some(trouble.clone());
                pulls_store::save_pull(tx.connection(), &pull)?;
                publish(tx, pull)?;
            }
        }
    }
    Ok(())
}

/// What is wrong with the whole host, so nothing else is asked before then.
fn set_problem(tx: &Tx<'_>, host: &str, wait_until_ms: i64, failures: u32, problem: Trouble) -> Result<()> {
    pulls_store::stop_checking(tx.connection(), host)?;
    let account = Account { wait_until_ms, failures, problem: Some(problem) };
    pulls_store::save_account(tx.connection(), host, &account)
}

/// Runs a queue for each code host.
pub struct PullsService {
    pub store: Store,
    pub hosts: CodeHosts,
}

#[async_trait::async_trait]
impl Service for PullsService {
    fn name(&self) -> &'static str {
        "pulls"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let Self { store, mut hosts } = *self;
        let mut queues = JoinSet::new();
        let mut running: BTreeMap<String, (Description, AbortHandle)> = BTreeMap::new();
        loop {
            // First, because it wakes no queue that has already planned.
            follow_all(&store, hosts.clone()).await.map_err(|error| anyhow::anyhow!("{error}"))?;
            let all = hosts.all();
            running.retain(|_, (known, queue)| {
                let stays = all.iter().any(|host| host.describe() == *known);
                if !stays {
                    queue.abort();
                }
                stays
            });
            for host in all {
                let about = host.describe();
                if !running.contains_key(&about.id) {
                    let queue = queues
                        .spawn(Queue::new(store.clone(), host).with_after_merge(hosts.after_merge()).run());
                    running.insert(about.id.clone(), (about, queue));
                }
            }
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = hosts.changed() => {}
                Some(ended) = queues.join_next() => match ended {
                    Err(error) if error.is_cancelled() => {}
                    ended => return Ok(ended?),
                },
            }
        }
    }
}
