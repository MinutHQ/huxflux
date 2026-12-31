use std::{sync::Arc, time::Duration};

use huxflux_kernel::Used;
use huxflux_pulls::{
    Answer, Changes, CodeHost, Description, Details, FoundRepository, HostCapability, HostError,
    HostErrorKind, MergeOrder, MergeState, Merging, NewPull, Request, Summary,
};
use huxflux_store::Clock;
use serde::de::IgnoredAny;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    github_address,
    github_answer::{error, limited, read, together, used},
    github_blockers::merge_state,
    github_changes::{Cursor, Listed, PAGE, Repository, path},
    github_connection::{Ask, Connection, Reply},
    github_merge::{merging, progress},
    github_more::{MOST_MORE_PAGES, Page},
    github_open::{open_from, opening},
    github_program::unavailable,
    github_query::{Answered, Limit, Queried, is_limited, query},
    github_review::{Asked, Found, WithLine, WithPull, deleting, drafted, drafting, line_query, pull_query},
    github_state::{Stated, state_query},
};

const LONGEST: Duration = Duration::from_secs(20);
/// How far back to look when nothing is known yet, and at most later.
const FIRST_PAGES: usize = 2;
const MOST_PAGES: usize = 4;

/// One GitHub, such as `github.com` or a company's own.
pub struct Github {
    domain: String,
    connection: Arc<dyn Connection>,
    clock: Clock,
}

impl Github {
    pub fn new(domain: &str, connection: Arc<dyn Connection>, clock: Clock) -> Self {
        Self { domain: domain.to_ascii_lowercase(), connection, clock }
    }

    async fn send(&self, ask: Ask) -> Answer<Reply> {
        let Answer { result, used } = self.raw(ask).await;
        let result = result.and_then(|reply| error(&reply, self.clock.now()).map_or(Ok(reply), Err));
        Answer { result, used }
    }

    /// Also if it is an error.
    async fn raw(&self, ask: Ask) -> Answer<Reply> {
        let reply = timeout(LONGEST, self.connection.send(ask)).await;
        let reply = match reply.unwrap_or_else(|_| Err(unavailable("GitHub took too long to answer."))) {
            Ok(reply) => reply,
            Err(error) => return Answer { result: Err(error), used: None },
        };
        let used = used(&reply, 1);
        Answer { result: Ok(reply), used }
    }

    async fn get(&self, path: String, known: Option<String>) -> Answer<Reply> {
        self.send(Ask { known, ..Ask::get(path) }).await
    }

    /// GitHub says that a limit is used up in an answer that looks like a success.
    async fn graphql<T: Queried>(&self, body: Value, used: &mut Option<Used>) -> Result<T, HostError> {
        let answer = self.send(Ask::post("graphql".into(), body)).await;
        let reply = match answer.result {
            Ok(reply) => reply,
            Err(error) => {
                *used = together(*used, answer.used);
                return Err(error);
            }
        };
        let found: T = read(&reply.body)?;
        let cost = found.limit().map(Limit::used).or(answer.used);
        *used = together(*used, cost);
        if is_limited(found.errors()) {
            return Err(limited(&reply, self.clock.now()));
        }
        Ok(found)
    }

    async fn state(
        &self,
        repository: &str,
        number: u64,
        used: &mut Option<Used>,
    ) -> Result<MergeState, HostError> {
        let (mut contexts, mut after) = (Vec::new(), None);
        loop {
            let query = state_query(repository, number, after.as_deref());
            let mut stated: Stated = self.graphql(query, used).await?;
            // Only administrators may see that part, and only they need it.
            stated.errors.retain(|error| !error.is_about("branchProtectionRule"));
            if let Some(error) = stated.errors.first() {
                return Err(error.meaning());
            }
            let mut base = stated.data.and_then(|data| data.repository).ok_or_else(nothing)?;
            let mut pull = base.pull_request.take().ok_or_else(nothing)?;
            let nodes = std::mem::take(&mut pull.commits.nodes);
            let rollup = nodes.into_iter().flatten().next().and_then(|node| node.commit.status_check_rollup);
            let next = rollup.as_ref().and_then(|rollup| rollup.contexts.rest());
            contexts.extend(rollup.into_iter().flat_map(|rollup| rollup.contexts.all()));
            if next.is_none() {
                return Ok(merge_state(&base, &pull, contexts));
            }
            after = next;
        }
    }

    async fn progress(&self, ask: Ask, order: Option<&MergeOrder>) -> Answer<Merging> {
        let Answer { result, used } = self.raw(ask).await;
        let result = result.and_then(|reply| match error(&reply, self.clock.now()) {
            // These say more than that something is wrong.
            Some(error) if !matches!(reply.status, 400 | 404 | 405 | 409 | 422) => Err(error),
            _ => progress(&reply, order),
        });
        Answer { result, used }
    }

    async fn draft(
        &self,
        repository: &str,
        number: u64,
        is_draft: bool,
        used: &mut Option<Used>,
    ) -> Result<Summary, HostError> {
        let found: Found<Asked<WithPull>> = self.graphql(pull_query(repository, number), used).await?;
        if let Some(error) = found.errors.first() {
            return Err(error.meaning());
        }
        let pull = found.data.and_then(|data| data.repository).and_then(|found| found.pull_request);
        let pull = pull.ok_or_else(nothing)?;
        if pull.brief.is_draft == is_draft {
            return Ok(pull.brief.summary());
        }
        drafted(self.graphql(drafting(&pull.id, is_draft), used).await?)
    }

    async fn delete(
        &self,
        repository: &str,
        line: &str,
        commit: &str,
        used: &mut Option<Used>,
    ) -> Result<(), HostError> {
        let found: Found<Asked<WithLine>> = self.graphql(line_query(repository, line), used).await?;
        if let Some(error) = found.errors.first() {
            return Err(error.meaning());
        }
        let found = found.data.and_then(|data| data.repository).ok_or_else(nothing)?;
        let Some(target) = found.line.and_then(|line| line.target) else { return Ok(()) };
        if target.oid != commit {
            let message = "It has newer commits, so it stays.".into();
            return Err(HostError { kind: HostErrorKind::Outdated, message });
        }
        let deleted: Found<IgnoredAny> = self.graphql(deleting(&found.id, line, commit), used).await?;
        deleted.errors.first().map_or(Ok(()), |error| Err(error.refusal()))
    }

    async fn list(
        &self,
        repository: &str,
        known: Option<&Cursor>,
        used: &mut Option<Used>,
    ) -> Result<Changes, HostError> {
        let since_ms = known.map(|cursor| cursor.newest_ms);
        let mut next = known.cloned().unwrap_or_default();
        let mut pulls: Vec<Summary> = Vec::new();
        for page in 1..=if known.is_some() { MOST_PAGES } else { FIRST_PAGES } {
            let version = next.version.clone().filter(|_| page == 1);
            let answer = self.get(path(repository, page), version).await;
            *used = together(*used, answer.used);
            let reply = answer.result?;
            if reply.status == 304 {
                return Ok(Changes { pulls, cursor: next.text(), is_complete: true });
            }
            let listed: Vec<Listed> = read(&reply.body)?;
            let is_last = listed.len() < PAGE;
            let listed: Vec<Summary> = listed.into_iter().map(Into::into).collect();
            if page == 1 {
                let newest = listed.first().map_or(0, |pull| pull.updated_at_ms);
                next = Cursor {
                    newest_ms: newest.max(next.newest_ms),
                    version: reply.header("etag").map(Into::into),
                };
            }
            // Two changes can have the same time, so what is as old as the last answer counts too.
            let is_new = |pull: &Summary| since_ms.is_none_or(|since| pull.updated_at_ms >= since);
            let is_end = is_last || listed.last().is_some_and(|pull| !is_new(pull));
            for pull in listed.into_iter().filter(is_new) {
                // A change while reading moves the others to the next page.
                if !pulls.iter().any(|known| known.number == pull.number) {
                    pulls.push(pull);
                }
            }
            if is_end {
                return Ok(Changes { pulls, cursor: next.text(), is_complete: true });
            }
        }
        Ok(Changes { pulls, cursor: next.text(), is_complete: false })
    }
}

#[async_trait::async_trait]
impl CodeHost for Github {
    fn describe(&self) -> Description {
        Description {
            id: self.domain.clone(),
            name: "GitHub".into(),
            pull: "pull request".into(),
            capabilities: vec![
                HostCapability::Open,
                HostCapability::Draft,
                HostCapability::SetDraft,
                HostCapability::AskReviewers,
                HostCapability::Merge,
                HostCapability::MergePastRequirements,
                HostCapability::DeleteLine,
            ],
        }
    }

    fn recognise(&self, address: &str) -> Option<String> {
        github_address::repository(&self.domain, address)
    }

    fn recognise_pull(&self, address: &str) -> Option<(String, u64)> {
        github_address::pull(&self.domain, address)
    }

    fn limit_of(&self, request: Request) -> &'static str {
        match request {
            Request::Repository
            | Request::Changes
            | Request::Open
            | Request::AskReviewers
            | Request::Merge => "rest",
            Request::Details | Request::SetDraft | Request::MergeState | Request::DeleteLine => "graphql",
        }
    }

    async fn repository(&self, name: &str) -> Answer<FoundRepository> {
        let Answer { result, used } = self.get(format!("repos/{name}"), None).await;
        let result = result.and_then(|reply| read::<Repository>(&reply.body)).map(|found| FoundRepository {
            name: found.full_name.to_ascii_lowercase(),
            parent: found.parent.map(|parent| parent.full_name.to_ascii_lowercase()),
            main_line: found.default_branch,
        });
        Answer { result, used }
    }

    async fn open(&self, repository: &str, new: &NewPull) -> Answer<Summary> {
        let ask = Ask::post(format!("repos/{repository}/pulls"), opening(repository, new));
        let Answer { result, used } = self.send(ask).await;
        let mut refused = match result {
            Ok(reply) => return Answer { result: read::<Listed>(&reply.body).map(Into::into), used },
            Err(error) if error.kind == HostErrorKind::Unsupported => error,
            Err(error) => return Answer { result: Err(error), used },
        };
        // GitHub refuses a second one for the same lines like everything else.
        let Answer { result, used: more } = self.get(open_from(repository, new), None).await;
        let used = together(used, more);
        let found = result.and_then(|reply| read::<Vec<Listed>>(&reply.body)).unwrap_or_default();
        if let Some(one) = found.into_iter().next() {
            return Answer { result: Ok(one.into()), used };
        }
        refused.kind = HostErrorKind::Conflict;
        Answer { result: Err(refused), used }
    }

    async fn changes(&self, repository: &str, cursor: Option<&str>) -> Answer<Changes> {
        let mut used = None;
        let result = self.list(repository, cursor.and_then(Cursor::parse).as_ref(), &mut used).await;
        Answer { result, used }
    }

    async fn details(&self, repository: &str, numbers: &[u64]) -> Answer<Vec<Details>> {
        let ask = Ask::post("graphql".into(), query(repository, numbers));
        let Answer { result, used } = self.send(ask).await;
        let reply = match result {
            Ok(reply) => reply,
            Err(error) => return Answer { result: Err(error), used },
        };
        let mut answered: Answered = match read(&reply.body) {
            Ok(answered) => answered,
            Err(error) => return Answer { result: Err(error), used },
        };
        let mut used = answered.used().or(used);
        if is_limited(&answered.errors) {
            return Answer { result: Err(limited(&reply, self.clock.now())), used };
        }
        for _ in 0..MOST_MORE_PAGES {
            let Some(missing) = answered.missing() else { break };
            let page: Result<Page, _> = self.graphql(missing.query(repository), &mut used).await;
            if let Err(error) = page.and_then(|page| answered.add(&missing, page)) {
                return Answer { result: Err(error), used };
            }
        }
        Answer { result: answered.into_details(), used }
    }

    async fn set_draft(&self, repository: &str, number: u64, is_draft: bool) -> Answer<Summary> {
        let mut used = None;
        let result = self.draft(repository, number, is_draft, &mut used).await;
        Answer { result, used }
    }

    async fn ask_reviewers(&self, repository: &str, number: u64, names: &[String]) -> Answer<()> {
        let path = format!("repos/{repository}/pulls/{number}/requested_reviewers");
        let Answer { result, used } = self.send(Ask::post(path, json!({ "reviewers": names }))).await;
        Answer { result: result.map(drop).map_err(impossible), used }
    }

    async fn merge_state(&self, repository: &str, number: u64) -> Answer<MergeState> {
        let mut used = None;
        let result = self.state(repository, number, &mut used).await;
        Answer { result, used }
    }

    async fn merge(&self, repository: &str, number: u64, order: &MergeOrder) -> Answer<Merging> {
        let path = format!("repos/{repository}/pulls/{number}/merge-async");
        self.progress(Ask::put(path, merging(order)), Some(order)).await
    }

    async fn merging(&self, repository: &str, number: u64, ticket: &str) -> Answer<Merging> {
        let path = format!("repos/{repository}/pulls/{number}/merge-async/{ticket}");
        self.progress(Ask::get(path), None).await
    }

    async fn delete_line(&self, repository: &str, line: &str, commit: &str) -> Answer<()> {
        let mut used = None;
        let result = self.delete(repository, line, commit, &mut used).await;
        Answer { result, used }
    }
}

fn nothing() -> HostError {
    let message = "GitHub doesn't have this, or your account may not see it.".into();
    HostError { kind: HostErrorKind::NotFound, message }
}

/// GitHub's word for a request that it understood but can't do.
fn impossible(mut error: HostError) -> HostError {
    if error.kind == HostErrorKind::Unsupported {
        error.kind = HostErrorKind::Conflict;
    }
    error
}
