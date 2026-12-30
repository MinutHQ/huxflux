use std::{sync::Arc, time::Duration};

use huxflux_kernel::Used;
use huxflux_pulls::{
    Answer, Changes, CodeHost, Description, Details, FoundRepository, HostCapability, HostError,
    HostErrorKind, NewPull, Request, Summary,
};
use huxflux_store::Clock;
use tokio::time::timeout;

use crate::{
    github_address,
    github_answer::{error, limited, read, together, used},
    github_changes::{Cursor, Listed, PAGE, Repository, path},
    github_connection::{Ask, Connection, Reply},
    github_open::{open_from, opening},
    github_program::unavailable,
    github_query::{Answered, query},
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
        let reply = timeout(LONGEST, self.connection.send(ask)).await;
        let reply = match reply.unwrap_or_else(|_| Err(unavailable("GitHub took too long to answer."))) {
            Ok(reply) => reply,
            Err(error) => return Answer { result: Err(error), used: None },
        };
        let used = used(&reply, 1);
        Answer { result: error(&reply, self.clock.now()).map_or(Ok(reply), Err), used }
    }

    async fn get(&self, path: String, known: Option<String>) -> Answer<Reply> {
        self.send(Ask { path, known, body: None }).await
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
            capabilities: vec![HostCapability::Open, HostCapability::Draft],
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
            Request::Repository | Request::Changes | Request::Open => "rest",
            Request::Details => "graphql",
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
        let ask = Ask {
            path: format!("repos/{repository}/pulls"),
            known: None,
            body: Some(opening(repository, new)),
        };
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
        let ask = Ask { path: "graphql".into(), known: None, body: Some(query(repository, numbers)) };
        let Answer { result, used } = self.send(ask).await;
        let reply = match result {
            Ok(reply) => reply,
            Err(error) => return Answer { result: Err(error), used },
        };
        let answered: Answered = match read(&reply.body) {
            Ok(answered) => answered,
            Err(error) => return Answer { result: Err(error), used },
        };
        let used = answered.used().or(used);
        if answered.is_limited() {
            return Answer { result: Err(limited(&reply, self.clock.now())), used };
        }
        Answer { result: answered.into_details(), used }
    }
}
