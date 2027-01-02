//! A GitLab on this computer, below a path. Its answers have the form that GitLab's documentation shows.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use huxflux_hostkit::Fault;
use huxflux_pulls::{Author, Details, PullState};
use huxflux_store::Clock;
use serde_json::{Value, json};
use url::{Url, form_urlencoded};

use super::{answers, faults::faulty, merges::Merges};

pub(crate) const TOKEN: &str = "very-secret";
const MINUTE_S: i64 = 60;

pub(crate) struct Project {
    pub(crate) id: u64,
    pub(crate) path: String,
    pub(crate) parent: Option<u64>,
    old: Vec<String>,
    pub(crate) pulls: Vec<Merge>,
    pub(crate) has_trains: bool,
    /// Whether this account may merge here.
    pub(crate) can_merge: bool,
}

/// A merge request.
pub(crate) struct Merge {
    pub(crate) details: Details,
    /// The commit and the checks of the last pipeline, which stays when a newer commit has none yet.
    pub(crate) pipeline: Option<(String, Vec<huxflux_pulls::Check>)>,
}

#[derive(Default)]
pub(crate) struct Known {
    pub(crate) projects: Vec<Project>,
    /// By name, whether they are developers.
    people: BTreeMap<String, (u64, bool)>,
    faults: VecDeque<Option<Fault>>,
    /// Fields that differ in the answer to a path below the project, or all of it.
    differs: BTreeMap<String, Value>,
    /// The whole answer to the next request.
    next: Option<Said>,
    requests: Vec<String>,
    /// How many there may be in a minute.
    size: Option<u32>,
    used: BTreeMap<i64, u32>,
    refused: u32,
    pub(crate) merges: Merges,
}

#[derive(Clone)]
pub(crate) struct Server {
    /// Where the user says it is.
    pub(crate) address: String,
    pub(crate) clock: Clock,
    known: Arc<Mutex<Known>>,
}

pub(crate) type Said = (u16, Vec<(&'static str, String)>, Value);

impl Server {
    pub(crate) async fn start(clock: Clock) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/git", listener.local_addr().unwrap());
        let server = Self { address, clock, known: Arc::default() };
        server.known().people.insert(huxflux_hostkit::ME.into(), (1, true));
        let app = axum::Router::new().fallback(answer).with_state(server.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        server
    }

    pub(crate) fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap()
    }

    pub(crate) fn add(&self, path: &str, parent: Option<&str>) {
        let mut known = self.known();
        let parent = parent.map(|parent| known.project(parent).unwrap().id);
        let id = 10 + u64::try_from(known.projects.len()).unwrap();
        let (path, old, pulls) = (path.into(), Vec::new(), Vec::new());
        known.projects.push(Project { id, path, parent, old, pulls, has_trains: false, can_merge: true });
    }

    pub(crate) fn rename(&self, from: &str, to: &str) {
        let mut known = self.known();
        let project = known.projects.iter_mut().find(|project| project.path == from).unwrap();
        project.old.push(std::mem::replace(&mut project.path, to.into()));
    }

    pub(crate) fn put(&self, path: &str, details: Details) {
        let mut known = self.known();
        let authors = details.comments.iter().map(|one| &one.author);
        let authors = authors.chain(details.reviews.iter().map(|one| &one.author));
        let in_threads = details.threads.iter().flat_map(|one| &one.comments).map(|one| &one.author);
        let people = authors.chain(in_threads).map(|Author { name, is_trusted, .. }| (name, is_trusted));
        let asked = details.review_requests.iter().filter_map(|one| one.name.as_ref());
        for (name, is_trusted) in people.chain(asked.map(|name| (name, &true))) {
            let id = 1 + u64::try_from(known.people.len()).unwrap();
            known.people.entry(name.clone()).or_insert((id, *is_trusted));
        }
        let project = known.projects.iter_mut().find(|project| project.path == path).unwrap();
        let place = project.pulls.iter().position(|old| old.details.summary.number == details.summary.number);
        let before = place.and_then(|place| project.pulls.remove(place).pipeline);
        let ran = Some((details.summary.commit.clone(), details.checks.clone()));
        let pipeline = if details.checks.is_empty() { before } else { ran };
        project.pulls.push(Merge { details, pipeline });
    }

    /// Changes one, and when it was last updated.
    pub(crate) fn update(&self, path: &str, number: u64, change: impl FnOnce(&mut Details)) {
        let mut details = self.get(path, number);
        change(&mut details);
        details.summary.updated_at_ms = self.clock.now().as_millisecond();
        self.put(path, details);
    }

    pub(crate) fn get(&self, path: &str, number: u64) -> Details {
        self.known().project(path).unwrap().pull(number).unwrap().details.clone()
    }

    /// From now on, the answer to `path`, which starts below its project, has these fields, or is this list.
    pub(crate) fn differs(&self, path: &str, answer: Value) {
        self.known().differs.insert(path.into(), answer);
    }

    pub(crate) fn fail(&self, after: usize, fault: Fault) {
        let mut known = self.known();
        known.faults = (0..after).map(|_| None).chain([Some(fault)]).collect();
    }

    pub(crate) fn say_next(&self, answer: Said) {
        self.known().next = Some(answer);
    }

    pub(crate) fn limit(&self, size: u32) {
        self.known().size = Some(size);
    }

    /// The most in any minute, all together, and how many of them were too many.
    pub(crate) fn used(&self) -> (u32, u32, u32) {
        let known = self.known();
        (known.used.values().copied().max().unwrap_or(0), known.used.values().sum(), known.refused)
    }

    /// The paths since the last call.
    pub(crate) fn requests(&self) -> Vec<String> {
        std::mem::take(&mut self.known().requests)
    }

    fn respond(&self, method: &Method, uri: &Uri, headers: &HeaderMap, body: &[u8]) -> Response {
        let mut known = self.known();
        let path = uri.path().strip_prefix("/git/api/v4/").unwrap_or_default().to_owned();
        known.requests.push(path.clone());
        let minute = self.clock.now().as_second() / MINUTE_S;
        *known.used.entry(minute).or_default() += 1;
        let used = known.used.get(&minute).copied().unwrap_or_default();
        let fault = known.faults.pop_front().flatten();
        if let Some(refused) = fault.and_then(faulty) {
            return refused;
        }
        if known.size.is_some_and(|size| used > size) {
            known.refused += 1;
            return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "60")], "Retry later\n").into_response();
        }
        if headers.get("private-token").is_none_or(|token| token != TOKEN) {
            return said((401, Vec::new(), json!({ "message": "401 Unauthorized" })));
        }
        if let Some(next) = known.next.take() {
            return said(next);
        }
        let query: Vec<(String, String)> =
            form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes()).into_owned().collect();
        let now_ms = self.clock.now().as_millisecond();
        let mut answer = if let Some(answer) = known.act(method, &path, body, &self.address, now_ms) {
            answer
        } else if *method == Method::POST {
            let new = serde_json::from_slice(body).unwrap();
            known.open(&path, &new, &self.address, now_ms)
        } else {
            known.read(&path, &query, &self.address)
        };
        if fault == Some(Fault::Lost) {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        // The documentation says that these don't have it.
        let is_counted = path.contains("/merge_requests");
        if let Some(size) = known.size.filter(|_| is_counted) {
            let reset = (minute + 1) * MINUTE_S;
            answer.1.push(("ratelimit-limit", size.to_string()));
            answer.1.push(("ratelimit-remaining", size.saturating_sub(used).to_string()));
            answer.1.push(("ratelimit-reset", reset.to_string()));
        }
        said(answer)
    }
}

pub(crate) fn said((status, headers, body): Said) -> Response {
    let status = StatusCode::from_u16(status).unwrap();
    let text = if status == StatusCode::NO_CONTENT { String::new() } else { body.to_string() };
    let mut response = (status, text).into_response();
    for (name, value) in headers {
        response.headers_mut().insert(name, value.parse().unwrap());
    }
    response
}

pub(crate) fn missing(what: &str) -> Said {
    (404, Vec::new(), json!({ "message": format!("404 {what} Not Found") }))
}

impl Project {
    pub(crate) fn pull(&self, number: u64) -> Option<&Merge> {
        self.pulls.iter().find(|pull| pull.details.summary.number == number)
    }
}

impl Known {
    /// By its ID or path, in any case.
    fn project(&self, name: &str) -> Option<&Project> {
        let is_it =
            |project: &&Project| project.id.to_string() == name || project.path.eq_ignore_ascii_case(name);
        self.projects.iter().find(is_it)
    }

    fn read(&self, path: &str, query: &[(String, String)], address: &str) -> Said {
        if path == "user" {
            return (200, Vec::new(), json!({ "id": 1, "username": huxflux_hostkit::ME }));
        }
        let Some(rest) = path.strip_prefix("projects/") else { return missing("Page") };
        let (name, rest) = rest.split_once('/').unwrap_or((rest, ""));
        let name = name.replace("%2F", "/");
        if let Some(moved) = self.projects.iter().find(|project| project.old.contains(&name)) {
            let query = form_urlencoded::Serializer::new(String::new()).extend_pairs(query).finish();
            let to = format!("{address}/api/v4/projects/{}/{rest}?{query}", moved.id).replace("/?", "?");
            return (301, vec![("location", to)], json!({ "message": "Moved" }));
        }
        let Some(project) = self.project(&name) else { return missing("Project") };
        let mut answer = self.about(project, rest, query, address);
        match (self.differs.get(rest), &mut answer.2) {
            (Some(Value::Object(fields)), Value::Object(answer)) => answer.extend(fields.clone()),
            (Some(other), answer) => *answer = other.clone(),
            (None, _) => {}
        }
        answer
    }

    fn about(&self, project: &Project, rest: &str, query: &[(String, String)], address: &str) -> Said {
        let id_of = |name: &str| self.people[name].0;
        let ok = |answer| (200, Vec::new(), answer);
        let parts: Vec<_> = rest.split('/').collect();
        let number = parts.get(1).and_then(|number| number.parse().ok()).unwrap_or(0);
        match (parts.as_slice(), project.pull(number)) {
            ([""], _) => {
                let parent = project.parent.and_then(|id| self.project(&id.to_string()));
                ok(answers::project(project, parent))
            }
            (["merge_requests"], _) => paged(&self.list(project, query, address), query),
            (["members", "all"], _) => {
                let wanted = |id: u64| query.contains(&("user_ids[]".into(), id.to_string()));
                let people = self.people.values().filter(|(id, _)| wanted(*id));
                let level = |is_trusted| if is_trusted { 30 } else { 20 };
                let members =
                    people.map(|(id, trusted)| json!({ "id": id, "access_level": level(*trusted) }));
                paged(&members.collect::<Vec<_>>(), query)
            }
            (["repository", "commits", sha, "statuses"], _) => {
                let of = |pull: &&Merge| pull.pipeline.as_ref().is_some_and(|(commit, _)| commit == sha);
                let checks = project.pulls.iter().find(of).and_then(|pull| pull.pipeline.as_ref());
                paged(&checks.map(|(_, checks)| answers::statuses(checks)).unwrap_or_default(), query)
            }
            // One that has an answer of its own is there.
            (["repository", "commits", _], _) if self.differs.contains_key(rest) => ok(Value::Null),
            (["merge_requests", _], Some(pull)) => ok(self.whole(project, pull, address)),
            (["merge_requests", _, "approvals"], Some(pull)) => ok(answers::approvals(pull, id_of)),
            (["merge_requests", _, "reviewers"], Some(pull)) => {
                paged(&answers::reviewers(pull, id_of), query)
            }
            (["merge_requests", _, "discussions"], Some(pull)) => {
                paged(&answers::discussions(pull, id_of), query)
            }
            _ => missing("Not"),
        }
    }

    /// As read alone.
    pub(crate) fn whole(&self, project: &Project, pull: &Merge, address: &str) -> Value {
        let mut answer = self.summary(project, pull, address);
        answers::add_details(&mut answer, project, pull);
        answer
    }

    fn summary(&self, project: &Project, pull: &Merge, address: &str) -> Value {
        let from = pull.details.summary.from.as_deref().unwrap_or_default();
        let moved = self.projects.iter().find(|project| project.old.iter().any(|old| old == from));
        let from = self.project(from).or(moved).map(|project| project.id);
        answers::summary(project, pull, from, address)
    }

    fn list(&self, project: &Project, query: &[(String, String)], address: &str) -> Vec<Value> {
        let asked =
            |name: &str| query.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str());
        assert_eq!(asked("scope"), Some("all"));
        let after =
            asked("updated_after").map(|text| text.parse::<jiff::Timestamp>().unwrap().as_millisecond());
        let mut pulls: Vec<_> = project.pulls.iter().collect();
        pulls.retain(|pull| after.is_none_or(|after| pull.details.summary.updated_at_ms >= after));
        pulls.sort_by_key(|pull| {
            let summary = &pull.details.summary;
            std::cmp::Reverse((summary.updated_at_ms, summary.number))
        });
        let mut found: Vec<_> = pulls.iter().map(|pull| self.summary(project, pull, address)).collect();
        for field in ["source_branch", "target_branch", "source_project_id", "state"] {
            let Some(wanted) = asked(field).filter(|wanted| *wanted != "all") else { continue };
            let is_it = |one: &Value| match one[field].as_u64() {
                Some(number) => wanted.parse() == Ok(number),
                None => one[field] == wanted,
            };
            found.retain(is_it);
        }
        found
    }

    fn open(&mut self, path: &str, new: &Value, address: &str, now_ms: i64) -> Said {
        let name = path.trim_start_matches("projects/").trim_end_matches("/merge_requests").to_owned();
        let from = self.project(&name).unwrap().path.clone();
        let to = new["target_project_id"].to_string();
        let text = |field: &str| new[field].as_str().unwrap().to_owned();
        let (line, base, title) = (text("source_branch"), text("target_branch"), text("title"));
        if line == "nothing" {
            let why = format!("The source branch \"{line}\" does not exist");
            return (422, Vec::new(), json!({ "message": { "base": [why] } }));
        }
        let project = self.projects.iter_mut().find(|project| project.id.to_string() == to).unwrap();
        let is_same = |pull: &&Merge| {
            let one = &pull.details.summary;
            (one.from.as_ref(), &one.line, &one.base) == (Some(&from), &line, &base) && one.state.is_open()
        };
        if let Some(same) = project.pulls.iter().find(is_same) {
            let number = same.details.summary.number;
            let why = format!("Another open merge request already exists for this source branch: !{number}");
            return (409, Vec::new(), json!({ "message": [why] }));
        }
        let number = 1 + u64::try_from(project.pulls.len()).unwrap();
        let mut details = huxflux_hostkit::pull(&from, number, &line, "c1", now_ms);
        let is_draft = title.starts_with("Draft: ");
        details.summary.state = if is_draft { PullState::Draft } else { PullState::Open };
        (details.summary.base, details.summary.title) = (base, title);
        project.pulls.push(Merge { details, pipeline: None });
        let project = self.project(&to).unwrap();
        (201, Vec::new(), self.summary(project, project.pull(number).unwrap(), address))
    }
}

fn paged(all: &[Value], query: &[(String, String)]) -> Said {
    let number =
        |name: &str| query.iter().find(|(known, _)| known == name).map(|(_, value)| value.parse().unwrap());
    let (page, size): (usize, usize) = (number("page").unwrap_or(1), number("per_page").unwrap_or(20));
    let pages = all.len().div_ceil(size);
    let next = if page < pages { (page + 1).to_string() } else { String::new() };
    let some: Vec<_> = all.iter().skip((page - 1) * size).take(size).cloned().collect();
    (200, vec![("x-next-page", next), ("x-total-pages", pages.to_string())], some.into())
}

async fn answer(
    State(server): State<Server>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    server.respond(&method, &uri, &headers, &body)
}

/// Where work is published to.
pub(crate) fn published_to(address: &str) -> String {
    let name = Url::parse(address).unwrap().host_str().unwrap().to_owned();
    format!("git@{name}:")
}
