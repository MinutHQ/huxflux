//! What GitLab says, as its documentation shows it, for what the tests describe in Huxflux's terms.

use huxflux_pulls::{
    Check, CheckState, Comment, Details, Mergeable, PullState, Reason, Review, ReviewRequest, ReviewState,
};
use serde_json::{Value, json};

use super::server::{Merge, Project};

pub(crate) fn time(ms: i64) -> String {
    let at = jiff::Timestamp::from_millisecond(ms).unwrap();
    at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub(crate) fn project(project: &Project, parent: Option<&Project>) -> Value {
    let Project { id, path, .. } = project;
    let mut answer = json!({
        "id": id, "path_with_namespace": path, "default_branch": "main", "merge_method": "merge",
        "squash_option": "default_off", "merge_trains_enabled": project.has_trains,
    });
    if let Some(parent) = parent {
        answer["forked_from_project"] = json!({ "id": parent.id, "path_with_namespace": parent.path });
        answer["mr_default_target_self"] = json!(false);
    }
    answer
}

pub(crate) fn summary(project: &Project, pull: &Merge, from: Option<u64>, address: &str) -> Value {
    let Details { summary, reviews, review_requests, .. } = &pull.details;
    let reviewers = reviews.iter().map(|one| one.author.name.as_str()).chain(asked(review_requests));
    let at = |state| summary.closed_at_ms.filter(|_| summary.state == state).map(time);
    let notes = pull.details.comments.len()
        + pull.details.threads.iter().map(|thread| thread.comments.len()).sum::<usize>();
    let state = match summary.state {
        PullState::Draft | PullState::Open => "opened",
        PullState::Merged => "merged",
        PullState::Closed => "closed",
    };
    json!({
        "id": 9000 + summary.number, "iid": summary.number, "project_id": project.id, "title": summary.title,
        "state": state, "draft": summary.state == PullState::Draft,
        "author": { "id": 1, "username": summary.author },
        "source_project_id": from, "target_project_id": project.id,
        "source_branch": summary.line, "target_branch": summary.base, "sha": summary.commit,
        "references": { "short": format!("!{}", summary.number), "full": format!("{}!{}", project.path, summary.number) },
        "web_url": format!("{address}/{}/-/merge_requests/{}", project.path, summary.number),
        "created_at": time(summary.created_at_ms), "updated_at": time(summary.updated_at_ms),
        "merged_at": at(PullState::Merged), "closed_at": at(PullState::Closed),
        "user_notes_count": notes, "has_conflicts": pull.details.merge.reasons.contains(&Reason::Conflicts),
        "reviewers": reviewers.map(|name| json!({ "username": name })).collect::<Vec<_>>(),
        "detailed_merge_status": merge_word(&pull.details),
    })
}

pub(crate) fn merge_word(details: &Details) -> &'static str {
    match (details.merge.mergeable, details.merge.reasons.first()) {
        _ if details.summary.state == PullState::Draft => "draft_status",
        (Mergeable::Yes, _) => "mergeable",
        (Mergeable::No, Some(Reason::Conflicts)) => "conflict",
        (Mergeable::No, Some(Reason::ReviewNeeded)) => "not_approved",
        (Mergeable::No, Some(Reason::ChangesRequested)) => "requested_changes",
        (Mergeable::No, Some(Reason::ChecksFailing | Reason::ChecksPending)) => "ci_must_pass",
        _ => "checking",
    }
}

/// What only the answer for a single one has.
pub(crate) fn add_details(answer: &mut Value, project: &Project, pull: &Merge) {
    answer["user"] = json!({ "can_merge": project.can_merge });
    answer["squash"] = json!(false);
    answer["merge_error"] = Value::Null;
    let Some((commit, checks)) = &pull.pipeline else { return };
    let has = |state| checks.iter().any(|check| check.state == state);
    let status = match (has(CheckState::Pending), has(CheckState::Failed)) {
        (true, _) => "running",
        (_, true) => "failed",
        _ => "success",
    };
    let id = 1000 + pull.details.summary.number;
    answer["head_pipeline"] = json!({
        "id": id, "sha": commit, "ref": pull.details.summary.line, "project_id": project.id, "status": status,
        "web_url": format!("https://code.example.com/{}/-/pipelines/{id}", project.path),
    });
}

pub(crate) fn statuses(checks: &[Check]) -> Vec<Value> {
    let word = |state| match state {
        CheckState::Pending => "running",
        CheckState::Passed => "success",
        CheckState::Failed => "failed",
        CheckState::Cancelled => "canceled",
        CheckState::Skipped => "skipped",
        CheckState::Unknown => "something_new",
    };
    let status = |check: &Check| {
        json!({
            "name": check.name, "status": word(check.state), "allow_failure": false, "sha": check.commit,
            "target_url": format!("https://code.example.com/jobs/{}", check.name),
        })
    };
    checks.iter().map(status).collect()
}

pub(crate) fn approvals(pull: &Merge, id_of: impl Fn(&str) -> u64) -> Value {
    let approved = pull.details.reviews.iter().filter(|review| review.state == ReviewState::Approved);
    let approved = approved.map(|Review { author, at_ms, .. }| {
        let user = json!({ "id": id_of(&author.name), "username": author.name });
        json!({ "user": user, "approved_at": time(*at_ms) })
    });
    json!({ "approved_by": approved.collect::<Vec<_>>() })
}

fn asked(requests: &[ReviewRequest]) -> impl Iterator<Item = &str> {
    requests.iter().filter_map(|one| one.name.as_deref())
}

pub(crate) fn reviewers(pull: &Merge, id_of: impl Fn(&str) -> u64) -> Vec<Value> {
    let state = |review: &Review| match review.state {
        ReviewState::Approved => "approved",
        ReviewState::ChangesRequested => "requested_changes",
        ReviewState::Dismissed => "unapproved",
        _ => "unreviewed",
    };
    let reviewer = |review: &Review| {
        let user = json!({ "id": id_of(&review.author.name), "username": review.author.name });
        json!({ "user": user, "state": state(review), "created_at": time(0) })
    };
    let waiting = asked(&pull.details.review_requests).map(|name| {
        let user = json!({ "id": id_of(name), "username": name });
        json!({ "user": user, "state": "unreviewed", "created_at": time(0) })
    });
    pull.details.reviews.iter().map(reviewer).chain(waiting).collect()
}

/// The words of the notes by GitLab itself are from memory.
pub(crate) fn discussions(pull: &Merge, id_of: impl Fn(&str) -> u64) -> Vec<Value> {
    let Details { summary, reviews, threads, comments, .. } = &pull.details;
    let mut id = summary.number * 10_000;
    let mut note = |by: &str, at_ms: i64, body: &str| {
        id += 1;
        json!({
            "id": id, "body": body, "author": { "id": id_of(by), "username": by }, "created_at": time(at_ms),
            "system": false, "resolvable": false,
        })
    };
    let mut all = Vec::new();
    for Comment { author, text, at_ms, .. } in comments {
        all.push(json!({ "id": "", "individual_note": true, "notes": [note(&author.name, *at_ms, text)] }));
    }
    for review in reviews {
        let words = match review.state {
            ReviewState::Approved => "approved this merge request",
            ReviewState::ChangesRequested => "requested changes",
            _ => "unapproved this merge request",
        };
        let mut said = note(&review.author.name, review.at_ms, words);
        said["system"] = json!(true);
        all.push(json!({ "id": "", "individual_note": true, "notes": [said] }));
    }
    for thread in threads {
        let notes = thread.comments.iter().map(|comment| {
            let mut said = note(&comment.author.name, comment.at_ms, &comment.text);
            said["resolvable"] = json!(true);
            said["resolved"] = json!(thread.is_resolved);
            said["position"] = json!({ "new_path": thread.file, "new_line": thread.line, "old_line": null });
            said
        });
        all.push(json!({ "id": thread.id, "individual_note": false, "notes": notes.collect::<Vec<_>>() }));
    }
    all
}
