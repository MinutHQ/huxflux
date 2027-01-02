//! What the example reaches instead of the internet: code hosts and sandboxes, all only in memory.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use huxflux_kernel::{Result, SandboxId};
use huxflux_protocol::{Ability, RunsIn};
use huxflux_pulls::{
    Answer, Blocker, Changes, CodeHost, Description, Details, FoundRepository, HostCapability, HostError,
    HostErrorKind, MergeMethod, MergeOrder, MergeState, Merging, PullState, Request, Summary,
};
use huxflux_sandboxes::{Abilities, Blueprint, Found, SandboxKind};
use huxflux_store::Clock;
use tokio::sync::SetOnce;

const BUSY_MS: i64 = 40 * 60 * 1000;

/// The ones of this example.
pub(crate) struct Hosts {
    pub(crate) code: Arc<ExampleHost>,
    /// Where the user has to sign in first.
    pub(crate) signed_out: Arc<ExampleHost>,
    /// Refuses more requests for now.
    pub(crate) busy: Arc<ExampleHost>,
}

impl Hosts {
    pub(crate) fn new(clock: &Clock) -> Self {
        let host = |name, title, mood| {
            Arc::new(ExampleHost {
                name,
                title,
                mood,
                asked: AtomicU64::new(0),
                clock: clock.clone(),
                pulls: Mutex::default(),
            })
        };
        Self {
            code: host("code.example", "Code Example", Mood::Works),
            signed_out: host("code.meadow.example", "Meadow Code", Mood::SignedOut),
            busy: host("code.harbour.example", "Harbour Code", Mood::Busy),
        }
    }

    pub(crate) fn all(&self) -> Vec<Arc<dyn CodeHost>> {
        vec![self.code.clone(), self.signed_out.clone(), self.busy.clone()]
    }

    /// How often the hub has read something there.
    pub(crate) fn asked(&self) -> u64 {
        [&self.code, &self.signed_out, &self.busy].iter().map(|host| host.asked.load(Relaxed)).sum()
    }
}

type Pulls = BTreeMap<(String, u64), Details>;

#[derive(Clone, Copy)]
enum Mood {
    Works,
    SignedOut,
    Busy,
}

/// Has the pull requests that the story puts there.
pub(crate) struct ExampleHost {
    name: &'static str,
    title: &'static str,
    mood: Mood,
    asked: AtomicU64,
    clock: Clock,
    pulls: Mutex<Pulls>,
}

impl ExampleHost {
    fn check<T>(&self, value: T) -> Answer<T> {
        self.asked.fetch_add(1, Relaxed);
        let title = self.title;
        let (kind, message) = match self.mood {
            Mood::Works => return answer(Ok(value)),
            Mood::SignedOut => {
                (HostErrorKind::NotSignedIn, format!("Sign in to {title} where the hub runs."))
            }
            Mood::Busy => {
                let until_ms = Some(self.now_ms() + BUSY_MS);
                (HostErrorKind::RateLimited { until_ms }, format!("{title} allows no more requests for now."))
            }
        };
        answer(Err(HostError { kind, message }))
    }

    fn pulls(&self) -> MutexGuard<'_, Pulls> {
        self.pulls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now_ms(&self) -> i64 {
        self.clock.now().as_millisecond()
    }

    /// Opens or replaces one. Returns the address of its page.
    pub(crate) fn put(&self, repository: &str, mut details: Details) -> String {
        details.summary.updated_at_ms = self.now_ms();
        let url = details.summary.url.clone();
        self.pulls().insert((repository.into(), details.summary.number), details);
        url
    }

    fn change<T>(
        &self,
        repository: &str,
        number: u64,
        act: impl FnOnce(&mut Details) -> std::result::Result<T, HostErrorKind>,
    ) -> Answer<T> {
        let now_ms = self.now_ms();
        let mut pulls = self.pulls();
        let found = pulls.get_mut(&(repository.into(), number)).ok_or(HostErrorKind::NotFound);
        let done = found.and_then(|details| {
            details.summary.updated_at_ms = now_ms;
            act(details)
        });
        let message = "The example's code host can't do this.";
        answer(done.map_err(|kind| HostError { kind, message: message.into() }))
    }
}

fn answer<T>(result: std::result::Result<T, HostError>) -> Answer<T> {
    Answer { result, used: None }
}

#[async_trait::async_trait]
impl CodeHost for ExampleHost {
    fn describe(&self) -> Description {
        let capabilities =
            vec![HostCapability::SetDraft, HostCapability::AskReviewers, HostCapability::Merge];
        Description {
            id: self.name.into(),
            name: self.title.into(),
            pull: "pull request".into(),
            capabilities,
        }
    }

    fn recognise(&self, address: &str) -> Option<String> {
        let rest = address.strip_prefix("https://")?.strip_prefix(self.name)?;
        Some(rest.trim_matches('/').into())
    }

    fn recognise_pull(&self, address: &str) -> Option<(String, u64)> {
        let (repository, number) = address.split_once("/pull/")?;
        Some((self.recognise(repository)?, number.parse().ok()?))
    }

    fn limit_of(&self, _: Request) -> &'static str {
        "all"
    }

    async fn repository(&self, name: &str) -> Answer<FoundRepository> {
        self.check(FoundRepository { name: name.into(), parent: None, main_line: "main".into() })
    }

    async fn changes(&self, repository: &str, cursor: Option<&str>) -> Answer<Changes> {
        let since = cursor.and_then(|cursor| cursor.parse().ok()).unwrap_or(0);
        let pulls = self.pulls();
        let here = pulls.iter().filter(|((name, _), _)| name == repository).map(|(_, pull)| &pull.summary);
        let pulls: Vec<_> = here.filter(|pull| pull.updated_at_ms >= since).cloned().collect();
        let newest = pulls.iter().map(|pull| pull.updated_at_ms).max().unwrap_or(since);
        self.check(Changes { pulls, cursor: newest.to_string(), is_complete: true })
    }

    async fn details(&self, repository: &str, numbers: &[u64]) -> Answer<Vec<Details>> {
        let pulls = self.pulls();
        let find = |number: &u64| pulls.get(&(repository.into(), *number)).cloned();
        self.check(numbers.iter().filter_map(find).collect())
    }

    async fn set_draft(&self, repository: &str, number: u64, is_draft: bool) -> Answer<Summary> {
        self.change(repository, number, |pull| {
            pull.summary.state = if is_draft { PullState::Draft } else { PullState::Open };
            Ok(pull.summary.clone())
        })
    }

    async fn ask_reviewers(&self, repository: &str, number: u64, _: &[String]) -> Answer<()> {
        self.change(repository, number, |_| Ok(()))
    }

    async fn merge_state(&self, repository: &str, number: u64) -> Answer<MergeState> {
        self.change(repository, number, |pull| {
            let blocker = |reason: &_| Blocker { reason: *reason, name: None, note: None, can_skip: false };
            Ok(MergeState {
                summary: pull.summary.clone(),
                methods: vec![MergeMethod::Squash, MergeMethod::Merge],
                usual: Some(MergeMethod::Squash),
                blockers: pull.merge.reasons.iter().map(blocker).collect(),
                may_skip: false,
                is_queued: false,
                deletes_line: true,
            })
        })
    }

    async fn merge(&self, repository: &str, number: u64, order: &MergeOrder) -> Answer<Merging> {
        let now_ms = self.now_ms();
        self.change(repository, number, |pull| {
            if pull.summary.commit != order.commit {
                return Err(HostErrorKind::Outdated);
            }
            pull.summary.state = PullState::Merged;
            pull.summary.closed_at_ms = Some(now_ms);
            Ok(Merging::Merged)
        })
    }
}

/// Only says that its sandboxes run. No agent can work in one.
///
/// It isn't a cloud, because the hub needs a relay for those.
pub(crate) struct ExampleSandboxes {
    all: Mutex<Vec<Found>>,
    is_open: SetOnce<()>,
}

impl ExampleSandboxes {
    fn all(&self) -> MutexGuard<'_, Vec<Found>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has one that the hub doesn't know.
    pub(crate) fn new() -> Self {
        let unknown = Found { id: SandboxId::generate(), is_running: true, since_ms: None };
        Self { all: Mutex::new(vec![unknown]), is_open: SetOnce::new() }
    }

    /// Until then, the hub waits for the list.
    pub(crate) fn open(&self) {
        self.is_open.set(()).ok();
    }
}

#[async_trait::async_trait]
impl SandboxKind for ExampleSandboxes {
    fn name(&self) -> &'static str {
        "example"
    }

    fn title(&self) -> &'static str {
        "Example sandbox"
    }

    fn abilities(&self) -> Abilities {
        Abilities {
            runs_in: RunsIn::LocalSandbox,
            can: Ability::ALL.to_vec(),
            longest_minutes: Some(24 * 60),
        }
    }

    async fn check(&self) -> std::result::Result<(), String> {
        Ok(())
    }

    async fn start(&self, blueprint: &Blueprint) -> Result<()> {
        let mut all = self.all();
        all.retain(|one| one.id != blueprint.id);
        all.push(Found { id: blueprint.id, is_running: true, since_ms: None });
        Ok(())
    }

    async fn stop(&self, id: SandboxId) -> Result<()> {
        self.all().iter_mut().filter(|one| one.id == id).for_each(|one| one.is_running = false);
        Ok(())
    }

    async fn remove(&self, id: SandboxId) -> Result<()> {
        self.all().retain(|one| one.id != id);
        Ok(())
    }

    async fn list(&self) -> Result<Vec<Found>> {
        self.is_open.wait().await;
        Ok(self.all().clone())
    }
}
