//! What the GitLab of the tests does when something is to be changed, as GitLab's documentation describes it.

use std::collections::BTreeSet;

use axum::http::Method;
use huxflux_pulls::PullState;
use serde_json::{Value, json};

use super::{
    answers,
    server::{Known, Said, Server, missing},
};

#[derive(Default)]
pub(crate) struct Merges {
    /// How each one was merged, such as `1 squash` or `1 merge past the train`.
    done: Vec<String>,
    messages: Vec<Value>,
    in_train: BTreeSet<(String, u64)>,
    reviewers: Vec<String>,
    gone: BTreeSet<(String, String)>,
}

impl Server {
    pub(crate) fn merged(&self) -> Vec<String> {
        self.known().merges.done.clone()
    }

    /// What was sent with the merges.
    pub(crate) fn orders(&self) -> Vec<Value> {
        self.known().merges.messages.clone()
    }

    pub(crate) fn asked_reviewers(&self) -> Vec<String> {
        self.known().merges.reviewers.clone()
    }

    pub(crate) fn set(&self, path: &str, change: impl FnOnce(&mut super::server::Project)) {
        change(self.known().projects.iter_mut().find(|project| project.path == path).unwrap());
    }
}

impl Known {
    /// `None` for everything that only reads, and for opening.
    pub(crate) fn act(
        &mut self,
        method: &Method,
        path: &str,
        body: &[u8],
        address: &str,
        now_ms: i64,
    ) -> Option<Said> {
        let rest = path.strip_prefix("projects/")?;
        let (name, rest) = rest.split_once('/')?;
        let name = name.replace("%2F", "/");
        let is_it = |project: &super::server::Project| project.id.to_string() == name || project.path == name;
        let place = self.projects.iter().position(is_it)?;
        let project = self.projects[place].path.clone();
        let parts: Vec<_> = rest.split('/').collect();
        let body = || serde_json::from_slice::<Value>(body).unwrap();
        let number_at = |at: usize| parts.get(at).and_then(|number| number.parse::<u64>().ok());
        let ok = |answer| Some((200, Vec::new(), answer));
        match (method.as_str(), parts.as_slice()) {
            ("PUT", ["merge_requests", _, "merge"]) => {
                Some(self.merge(place, number_at(1)?, &body(), address, now_ms))
            }
            ("PUT", ["merge_requests", _]) => {
                let title = body()["title"].as_str().unwrap().to_owned();
                let pulls = &mut self.projects[place].pulls;
                let pull =
                    pulls.iter_mut().find(|pull| pull.details.summary.number == number_at(1).unwrap())?;
                let summary = &mut pull.details.summary;
                let is_draft = title.starts_with("Draft:");
                summary.state = if is_draft { PullState::Draft } else { PullState::Open };
                (summary.title, summary.updated_at_ms) = (title, now_ms);
                ok(self.read_whole(place, number_at(1)?, address))
            }
            ("POST", ["merge_requests", _, "notes"]) => {
                let body = body()["body"].as_str().unwrap().to_owned();
                let names = body.strip_prefix("/request_review ").expect("only this is written");
                let names = names.split(' ').map(|name| name.strip_prefix('@').unwrap().to_owned());
                self.merges.reviewers.extend(names);
                Some((202, Vec::new(), json!({ "summary": ["Requested a review."] })))
            }
            ("GET" | "POST", ["merge_trains", "merge_requests", _]) => {
                let (number, key) = (number_at(2)?, (project, number_at(2)?));
                if *method == Method::GET {
                    let waits = self.merges.in_train.contains(&key);
                    return if waits { ok(json!({ "status": "fresh" })) } else { Some(missing("Not")) };
                }
                let order = body();
                if let Some(refused) = self.refusal(place, number, &order) {
                    return Some(refused);
                }
                assert!(self.projects[place].has_trains);
                self.merges.in_train.insert(key);
                Some((201, Vec::new(), json!([{ "status": "fresh" }])))
            }
            ("GET" | "DELETE", ["repository", "branches", line]) => {
                let line = line.replace("%2F", "/");
                let mut pulls = self.projects[place].pulls.iter();
                let commit =
                    pulls.find(|pull| pull.details.summary.line == line)?.details.summary.commit.clone();
                if self.merges.gone.contains(&(project.clone(), line.clone())) {
                    return Some(missing("Branch"));
                }
                if *method == Method::DELETE {
                    self.merges.gone.insert((project, line));
                    return Some((204, Vec::new(), Value::Null));
                }
                ok(json!({ "name": line, "commit": { "id": commit } }))
            }
            _ => None,
        }
    }

    fn read_whole(&self, place: usize, number: u64, address: &str) -> Value {
        let project = &self.projects[place];
        self.whole(project, project.pull(number).unwrap(), address)
    }

    fn refusal(&self, place: usize, number: u64, order: &Value) -> Option<Said> {
        let project = &self.projects[place];
        let details = &project.pull(number).unwrap().details;
        let said = |status: u16, message: &str| Some((status, Vec::new(), json!({ "message": message })));
        if !project.can_merge {
            return said(401, "401 Unauthorized");
        }
        if !details.summary.state.is_open() || answers::merge_word(details) != "mergeable" {
            return said(405, "405 Method Not Allowed");
        }
        let is_newest = order["sha"] == *details.summary.commit;
        if is_newest { None } else { said(409, "SHA does not match HEAD of source branch") }
    }

    /// Goes past a merge train without a word, as GitLab did for years.
    fn merge(&mut self, place: usize, number: u64, order: &Value, address: &str, now_ms: i64) -> Said {
        if let Some(refused) = self.refusal(place, number, order) {
            return refused;
        }
        let project = &mut self.projects[place];
        let how = if order["squash"] == true { "squash" } else { "merge" };
        let past = if project.has_trains { " past the train" } else { "" };
        self.merges.done.push(format!("{number} {how}{past}"));
        self.merges.messages.push(order.clone());
        let pull = project.pulls.iter_mut().find(|pull| pull.details.summary.number == number).unwrap();
        let summary = &mut pull.details.summary;
        summary.state = PullState::Merged;
        (summary.updated_at_ms, summary.closed_at_ms) = (now_ms, Some(now_ms));
        (200, Vec::new(), self.read_whole(place, number, address))
    }
}
