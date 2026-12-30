use huxflux_kernel::{Result, Used};
use huxflux_store::Clock;
use huxflux_trackers::{
    Access, Answer, Filter, Issue, IssueComment, IssueState, Issues, Page, Person, Reply, Target, Tracker,
    TrackerError, TrackerErrorKind, TrackerInfo, Wire, find_key, pick,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use crate::{linear_answers as answers, linear_queries as queries};

const HOSTED: &str = "https://api.linear.app/graphql";
const PAGES: &str = "linear.app";

pub struct Linear {
    wire: Wire,
    address: Url,
}

impl Linear {
    pub fn new(clock: Clock) -> Result<Self> {
        Ok(Self::at(HOSTED.parse()?, Wire::new(clock)?))
    }

    /// For tests.
    pub fn at(address: Url, wire: Wire) -> Self {
        Self { wire, address }
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        access: &Access,
        (query, variables): (String, Value),
    ) -> Answer<T> {
        let request =
            self.wire.client.post(self.address.clone()).header("authorization", access.key.reveal());
        match self.wire.send(request.json(&json!({ "query": query, "variables": variables }))).await {
            Ok(reply) => Answer { used: used(&reply), result: self.read(reply) },
            Err(error) => Answer { result: Err(error), used: None },
        }
    }

    fn read<T: DeserializeOwned>(&self, reply: Reply) -> Result<T, TrackerError> {
        // Its errors say more than the status, which can even be a success.
        let is_used_up = reply.number("x-ratelimit-requests-remaining") == Some(0);
        let until_ms = reply.number("x-ratelimit-requests-reset").filter(|_| is_used_up);
        let checked = self.wire.check(&reply, None);
        let read = reply.read::<answers::Reply<T>>();
        match (read, checked) {
            (Ok(answers::Reply { errors, data }), checked) => match (errors.first(), data) {
                (Some(problem), _) => Err(problem.error(until_ms)),
                (None, Some(data)) => checked.map(|()| data),
                (None, None) => Err(checked.err().unwrap_or_else(|| strange("nothing"))),
            },
            (Err(error), checked) => Err(checked.err().unwrap_or(error)),
        }
    }
}

fn strange(what: &str) -> TrackerError {
    TrackerError { kind: TrackerErrorKind::Unavailable, message: format!("Linear answered {what}.") }
}

fn refused(message: &str) -> TrackerError {
    TrackerError { kind: TrackerErrorKind::Refused, message: message.into() }
}

fn used(reply: &Reply) -> Option<Used> {
    let number = |name: &str| u32::try_from(reply.number(&format!("x-ratelimit-requests-{name}"))?).ok();
    let resets_at_ms = reply.number("x-ratelimit-requests-reset")?;
    Some(Used { cost: 1, size: number("limit")?, remaining: number("remaining")?, resets_at_ms })
}

/// Goes on with what was found, or passes the problem on.
fn then<T, U>(answer: Answer<T>, change: impl FnOnce(T) -> Result<U, TrackerError>) -> Answer<U> {
    Answer { result: answer.result.and_then(change), used: answer.used }
}

#[async_trait::async_trait]
impl Tracker for Linear {
    fn describe(&self) -> TrackerInfo {
        TrackerInfo { id: "linear", name: "Linear", needs_address: false, needs_account: false }
    }

    fn recognise(&self, _: &Access, address: &Url) -> Option<String> {
        let mut path = address.path_segments()?;
        let (_, kind, key) = (path.next()?, path.next()?, path.next()?);
        if address.host_str() == Some(PAGES) && kind == "issue" { find_key(key) } else { None }
    }

    async fn person(&self, access: &Access) -> Answer<Person> {
        let answer = self.ask::<answers::Viewer>(access, (queries::VIEWER.into(), Value::Null)).await;
        then(answer, |viewer| Ok(viewer.into()))
    }

    async fn issues(&self, access: &Access, ids: &[String]) -> Answer<Issues> {
        let answer = self.ask::<answers::Found>(access, queries::issues(ids)).await;
        then(answer, |found| {
            let there = found.issues.nodes.into_iter().filter(answers::Read::is_there);
            let found: Vec<Issue> = there.map(|read| read.issue(access.person.as_deref())).collect();
            Ok(Issues { found, failed: Vec::new() })
        })
    }

    async fn matching(
        &self,
        access: &Access,
        filters: &[Filter],
        changed_within_ms: Option<i64>,
        page: Option<&str>,
    ) -> Answer<Page> {
        let query = queries::matching(filters, changed_within_ms, page);
        let answer = self.ask::<answers::Found>(access, query).await;
        then(answer, |found| Ok(found.page(access.person.as_deref())))
    }

    async fn comments(&self, access: &Access, issue: &str) -> Answer<Vec<IssueComment>> {
        let answer = self.ask::<answers::One<answers::Commented>>(access, queries::comments(issue)).await;
        then(answer, |one| Ok(one.issue.comments(access.person.as_deref())))
    }

    async fn move_issue(&self, access: &Access, issue: &str, to: &Target) -> Answer<IssueState> {
        let answer = self.ask::<answers::One<answers::WithTeam>>(access, queries::states(issue)).await;
        let Answer { result, used } = then(answer, |one| pick(&one.issue.states(), to).cloned());
        let state = match result {
            Ok(state) => state,
            Err(error) => return Answer { result: Err(error), used },
        };
        let answer = self.ask::<answers::Moved>(access, queries::move_issue(issue, &state)).await;
        then(answer, |moved| match moved.issue_update {
            answers::MovedIssue { success: true, issue: Some(issue) } => Ok(issue.state.into()),
            _ => Err(refused("Linear didn't move the issue.")),
        })
    }

    async fn comment(&self, access: &Access, issue: &str, once: &str, text: &str) -> Answer<String> {
        let answer = self.ask::<answers::Sent>(access, queries::comment(issue, once, text)).await;
        then(answer, |sent| {
            let sent = sent.comment_create;
            let is_sent = sent.success;
            sent.id().filter(|_| is_sent).ok_or_else(|| refused("Linear didn't accept the comment."))
        })
    }
}
