//! A GitHub on this computer. It counts what each request costs, as the real one does.

use std::{
    collections::{BTreeMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use huxflux_store::Clock;
use serde_json::{Value, json};

use super::{
    merges::{Merges, Settings},
    pull::Pull,
};

pub(crate) const SIZE: u32 = 5000;
const HOUR: i64 = 3600;

/// What a request gets in place of its answer.
#[derive(Clone)]
pub(crate) enum Fault {
    Status(u16, &'static [(&'static str, &'static str)], &'static str),
    /// It never answers.
    Silence,
    /// The answer that the last request for the same got, although more has changed.
    OldAnswer,
    /// Of the limit for details, which is a success to HTTP.
    LimitInBody,
    /// It does what was asked, but the answer is lost.
    Lost,
    /// The page of a network that wants a sign-in.
    Page,
    /// Nothing goes wrong, and the next one waits for another request.
    No,
}

#[derive(Default)]
pub(crate) struct Known {
    pub(crate) repositories: BTreeMap<String, Vec<Pull>>,
    renamed: BTreeMap<String, String>,
    parents: BTreeMap<String, String>,
    faults: VecDeque<Fault>,
    old: BTreeMap<String, (StatusCode, HeaderMap, String)>,
    requests: Vec<String>,
    /// By limit and hour.
    used: BTreeMap<(&'static str, i64), u32>,
    refused: u32,
    /// Sent with the next details.
    pub(crate) errors: Vec<Value>,
    pub(crate) merges: Merges,
}

#[derive(Clone)]
pub(crate) struct Server {
    pub(crate) url: String,
    clock: Clock,
    known: Arc<Mutex<Known>>,
}

impl Server {
    pub(crate) async fn start(clock: Clock) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = Self { url, clock, known: Arc::default() };
        let app = axum::Router::new().fallback(answer).with_state(server.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        server
    }

    pub(crate) fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap()
    }

    pub(crate) fn add_repository(&self, name: &str) {
        self.known().repositories.entry(name.into()).or_default();
    }

    pub(crate) fn rename(&self, from: &str, to: &str) {
        let mut known = self.known();
        let pulls = known.repositories.remove(from).unwrap();
        known.repositories.insert(to.into(), pulls);
        known.renamed.insert(from.to_lowercase(), to.into());
    }

    pub(crate) fn fork(&self, name: &str, of: &str) {
        self.add_repository(name);
        self.known().parents.insert(name.into(), of.into());
    }

    pub(crate) fn open(&self, repository: &str, pull: Pull) {
        let mut known = self.known();
        let pulls = known.repositories.entry(repository.into()).or_default();
        pulls.push(Pull { created: self.clock.now(), updated: self.clock.now(), ..pull });
    }

    /// Changes one, and when it was last updated.
    pub(crate) fn update(&self, repository: &str, number: u64, change: impl FnOnce(&mut Pull)) {
        self.change(repository, number, |pull| {
            change(pull);
            pull.updated = self.clock.now();
        });
    }

    /// Checks come and go without counting as an update.
    pub(crate) fn change(&self, repository: &str, number: u64, change: impl FnOnce(&mut Pull)) {
        let mut known = self.known();
        let pulls = known.repositories.get_mut(repository).unwrap();
        change(pulls.iter_mut().find(|pull| pull.number == number).unwrap());
    }

    /// Adds it, or replaces the one with its number.
    pub(crate) fn put(&self, repository: &str, pull: Pull) {
        let mut known = self.known();
        let pulls = known.repositories.get_mut(repository).unwrap();
        pulls.retain(|other| other.number != pull.number);
        pulls.push(pull);
    }

    pub(crate) fn fail(&self, faults: &[Fault]) {
        self.known().faults.extend(faults.iter().cloned());
    }

    pub(crate) fn set(&self, repository: &str, change: impl FnOnce(&mut Settings)) {
        change(self.known().settings(repository));
    }

    /// How pull requests were merged, such as `1 squash`.
    pub(crate) fn merged(&self) -> Vec<String> {
        self.known().merges.done.clone()
    }

    pub(crate) fn asked_reviewers(&self) -> Vec<String> {
        let all = self.known().merges.reviewers.clone();
        all.iter()
            .flat_map(|names| names.as_array().unwrap())
            .map(|name| name.as_str().unwrap().into())
            .collect()
    }

    pub(crate) fn add_error(&self, error: Value) {
        self.known().errors.push(error);
    }

    /// Since the last call.
    pub(crate) fn requests(&self) -> Vec<String> {
        std::mem::take(&mut self.known().requests)
    }

    /// The most that was used in any hour, and all together.
    pub(crate) fn used(&self, limit: &str) -> (u32, u32) {
        let known = self.known();
        let hours = known.used.iter().filter(|((name, _), _)| *name == limit).map(|(_, used)| *used);
        (hours.clone().max().unwrap_or(0), hours.sum())
    }

    pub(crate) fn refused(&self) -> u32 {
        self.known().refused
    }

    fn respond(&self, method: &Method, uri: &Uri, headers: &HeaderMap, body: &[u8]) -> Response {
        let path = uri.path().trim_start_matches('/').to_owned();
        let limit = if path == "graphql" { "graphql" } else { "rest" };
        let hour = self.clock.now().as_second() / HOUR;
        let mut known = self.known();
        let query = uri.query().unwrap_or_default();
        let is_first = query.is_empty() || query.ends_with("&page=1");
        known.requests.push(if is_first { path.clone() } else { format!("{path} more") });

        let fault = known.faults.pop_front();
        if let Some(Fault::Status(status, headers, message)) = fault {
            let body = json!({ "message": message }).to_string();
            let mut response = (StatusCode::from_u16(status).unwrap(), body).into_response();
            for (name, value) in headers {
                response.headers_mut().insert(*name, value.parse().unwrap());
            }
            return response;
        }
        if matches!(fault, Some(Fault::Page)) {
            return (StatusCode::OK, "<html>Sign in</html>").into_response();
        }
        let key = format!("{path}?{query}");
        if let (Some(Fault::OldAnswer), Some((status, headers, body))) = (&fault, known.old.get(&key)) {
            return (*status, headers.clone(), body.clone()).into_response();
        }

        let used = *known.used.entry((limit, hour)).or_default();
        let limit_in_body = matches!(fault, Some(Fault::LimitInBody));
        let (status, body, cost) = if used >= SIZE {
            known.refused += 1;
            (StatusCode::FORBIDDEN, json!({ "message": "API rate limit exceeded" }).to_string(), 0)
        } else if limit_in_body {
            (StatusCode::OK, json!({ "errors": [{ "type": "RATE_LIMITED" }] }).to_string(), 0)
        } else if let Some(said) = known.act(method, &path, body, self.clock.now()) {
            said
        } else if *method == Method::POST && path.ends_with("/pulls") {
            known.open(&path, body, self.clock.now())
        } else if *method == Method::POST {
            known.query(body, self.clock.now())
        } else {
            known.read(&path, query)
        };

        if matches!(fault, Some(Fault::Lost)) {
            return StatusCode::BAD_GATEWAY.into_response();
        }

        let mut hasher = DefaultHasher::new();
        body.hash(&mut hasher);
        let version = format!("W/\"{:x}\"", hasher.finish());
        let is_known =
            headers.get("if-none-match").is_some_and(|known| known.as_bytes() == version.as_bytes());
        let (status, body, cost) =
            if is_known { (StatusCode::NOT_MODIFIED, String::new(), 0) } else { (status, body, cost) };
        let used = used + cost;
        known.used.insert((limit, hour), used);
        let left = if limit_in_body { 0 } else { SIZE.saturating_sub(used) };
        // The real one says how much is left in the details too.
        let reset = jiff::Timestamp::from_second((hour + 1) * HOUR).unwrap();
        let body = body.replace(
            "\"RATE\"",
            &json!({
                "cost": cost, "limit": SIZE, "remaining": left, "resetAt": reset.to_string(),
            })
            .to_string(),
        );

        let mut headers = HeaderMap::new();
        headers.insert("etag", version.parse().unwrap());
        headers.insert("x-ratelimit-limit", SIZE.into());
        headers.insert("x-ratelimit-remaining", left.into());
        headers.insert("x-ratelimit-reset", reset.as_second().into());
        if status == StatusCode::OK {
            known.old.insert(key, (status, headers.clone(), body.clone()));
        }
        (status, headers, body).into_response()
    }
}

impl Known {
    fn find(&self, name: &str) -> Option<(&String, &Vec<Pull>)> {
        let name = self.renamed.get(name).map_or(name, String::as_str);
        self.repositories.iter().find(|(known, _)| known.eq_ignore_ascii_case(name))
    }

    fn read(&self, path: &str, query: &str) -> (StatusCode, String, u32) {
        let mut parts = path.trim_start_matches("repos/").splitn(3, '/');
        let name = format!("{}/{}", parts.next().unwrap(), parts.next().unwrap_or_default());
        let Some((name, pulls)) = self.find(&name) else {
            return (StatusCode::NOT_FOUND, json!({ "message": "Not Found" }).to_string(), 1);
        };
        if parts.next().is_none() {
            let parent = self.parents.get(name).map(|parent| json!({ "full_name": parent }));
            return (
                StatusCode::OK,
                json!({ "full_name": name, "parent": parent, "default_branch": "main" }).to_string(),
                1,
            );
        }
        if let Some(head) = query.strip_prefix("state=open&head=") {
            let line = head.split('&').next().unwrap().split_once("%3A").unwrap().1.replace("%2F", "/");
            let same = pulls.iter().filter(|pull| pull.line == line && pull.state == "OPEN");
            return (StatusCode::OK, Value::from_iter(same.map(|pull| pull.listed(name))).to_string(), 1);
        }
        let number = |key: &str| -> usize {
            let value = query.split('&').find_map(|pair| pair.strip_prefix(key)).unwrap();
            value.parse().unwrap()
        };
        assert!(query.contains("state=all&sort=updated&direction=desc"), "{query}");
        let (size, page) = (number("per_page="), number("page="));
        let mut pulls: Vec<_> = pulls.iter().collect();
        pulls.sort_by_key(|pull| std::cmp::Reverse((pull.updated, pull.number)));
        let listed: Vec<_> =
            pulls.into_iter().skip(size * (page - 1)).take(size).map(|pull| pull.listed(name)).collect();
        (StatusCode::OK, Value::from(listed).to_string(), 1)
    }

    /// As the documentation of GitHub describes it.
    fn open(&mut self, path: &str, body: &[u8], now: jiff::Timestamp) -> (StatusCode, String, u32) {
        let new: Value = serde_json::from_slice(body).unwrap();
        let name = path.trim_start_matches("repos/").trim_end_matches("/pulls").to_owned();
        let (owner, line) = new["head"].as_str().unwrap().split_once(':').unwrap();
        let refused = |message: String| {
            let problem = json!({ "message": "Validation Failed", "errors": [{ "message": message }] });
            (StatusCode::UNPROCESSABLE_ENTITY, problem.to_string(), 1)
        };
        if line == "nothing" {
            return refused("No commits between main and nothing".into());
        }
        let from = new["head_repo"].as_str().map(|fork| &*format!("{owner}/{fork}").leak());
        let pulls = self.repositories.get_mut(&name).unwrap();
        if pulls.iter().any(|pull| pull.line == line && pull.from == from && pull.state == "OPEN") {
            return refused(format!("A pull request already exists for {owner}:{line}."));
        }
        let number = u64::try_from(pulls.len()).unwrap() + 1;
        let is_draft = new["draft"].as_bool().unwrap();
        let pull =
            Pull { from, is_draft, created: now, updated: now, ..super::pull::open(number, line, "c") };
        let answer = pull.listed(&name).to_string();
        pulls.push(pull);
        (StatusCode::CREATED, answer, 1)
    }

    fn query(&mut self, body: &[u8], now: jiff::Timestamp) -> (StatusCode, String, u32) {
        let body: Value = serde_json::from_slice(body).unwrap();
        self.asked(&body, now).unwrap_or_else(|| self.details(&body))
    }

    fn details(&mut self, body: &Value) -> (StatusCode, String, u32) {
        let (variables, query) = (&body["variables"], body["query"].as_str().unwrap());
        let name =
            format!("{}/{}", variables["owner"].as_str().unwrap(), variables["name"].as_str().unwrap());
        let numbers: Vec<u64> = query
            .split("pullRequest(number: ")
            .skip(1)
            .map(|rest| rest.split(')').next().unwrap().parse().unwrap())
            .collect();
        let mut errors = std::mem::take(&mut self.errors);
        let mut found = serde_json::Map::new();
        let repository = self.find(&name);
        for number in &numbers {
            let alias = format!("p{number}");
            let is_hidden = errors.iter().any(|error| error["path"] == json!(["repository", alias]));
            let pull = repository
                .and_then(|(name, pulls)| Some((name, pulls.iter().find(|pull| pull.number == *number)?)));
            if pull.is_none() {
                errors.push(json!({ "type": "NOT_FOUND", "path": ["repository", alias], "message": "no" }));
            }
            let pull = pull.filter(|_| !is_hidden).map(|(name, pull)| pull.detailed(name));
            found.insert(alias, pull.unwrap_or_default());
        }
        let found = if repository.is_some() { Value::Object(found) } else { Value::Null };
        // The rule in GitHub's documentation: one point for 100 lists, and each thread is a list.
        let cost = u32::try_from(numbers.len() * 35).unwrap().div_ceil(100);
        let answer = json!({ "data": { "rateLimit": "RATE", "repository": found }, "errors": errors });
        (StatusCode::OK, answer.to_string(), cost)
    }
}

async fn answer(
    State(server): State<Server>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let is_silent = matches!(server.known().faults.front(), Some(Fault::Silence));
    if is_silent {
        server.known().faults.pop_front();
        std::future::pending::<()>().await;
    }
    server.respond(&method, &uri, &headers, &body)
}
