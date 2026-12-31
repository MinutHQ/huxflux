//! Merges through the one address where GitHub promises not to skip rules unless it is told to. The older ones let an
//! administrator's merge through whatever is missing, so they are never used, not even if this one doesn't exist.

use huxflux_pulls::{HostError, HostErrorKind, MergeMethod, MergeOrder, Merging};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{github_answer::read, github_connection::Reply};

const NOT_HERE: &str = "This GitHub is too old to merge from here safely. Merge it on its page.";

#[derive(Deserialize)]
struct Progress {
    #[serde(default)]
    status: String,
    #[serde(default)]
    details: Said,
    /// Of an ordinary error.
    #[serde(default)]
    message: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Said {
    message: String,
    uuid: Option<String>,
    merge_method: Option<String>,
    merge_action: Option<String>,
    expected_head_sha: Option<String>,
    bypass_rules: Option<bool>,
}

const fn method(order: &MergeOrder) -> &'static str {
    match order.method {
        MergeMethod::Merge => "merge",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
    }
}

const fn action(order: &MergeOrder) -> &'static str {
    if order.joins_queue { "merge_queue" } else { "direct_merge" }
}

/// Says everything outright, so that no default of GitHub decides.
pub(crate) fn merging(order: &MergeOrder) -> Value {
    let mut content = json!({
        "sha": order.commit, "merge_action": action(order), "bypass_rules": order.skip_requirements,
    });
    if let Some(fields) = content.as_object_mut().filter(|_| !order.joins_queue) {
        fields.insert("merge_method".into(), method(order).into());
        for (name, text) in [("commit_title", &order.title), ("commit_message", &order.text)] {
            if let Some(text) = text {
                fields.insert(name.into(), text.clone().into());
            }
        }
    }
    content
}

/// `order` is missing when it is only asked how the merge gets on.
pub(crate) fn progress(reply: &Reply, order: Option<&MergeOrder>) -> Result<Merging, HostError> {
    let failed = |kind, message: &str| Err(HostError { kind, message: message.into() });
    if reply.status == 404 && order.is_some() {
        return failed(HostErrorKind::Unsupported, NOT_HERE);
    }
    let Progress { status, details, message } = read(&reply.body)?;
    let Said { message: said, uuid, .. } = &details;
    match (reply.status, status.as_str()) {
        (409, _) if uuid.is_some() && order.is_some_and(|order| !details.is_same(order)) => {
            failed(HostErrorKind::Conflict, "GitHub is still busy with another merge of it.")
        }
        (200 | 202 | 409, "pending") => match uuid {
            Some(uuid) => Ok(Merging::Pending(uuid.clone())),
            None => failed(HostErrorKind::Unavailable, "GitHub didn't say which merge this is."),
        },
        (200, "merged") => Ok(Merging::Merged),
        (200, "enqueued") => Ok(Merging::Queued),
        _ => {
            let said = if said.is_empty() { &message } else { said };
            let is_newer = said.to_lowercase().contains("head") && said.to_lowercase().contains("modified")
                || said.to_lowercase().contains("sha");
            let kind = if is_newer { HostErrorKind::Outdated } else { HostErrorKind::Conflict };
            failed(kind, &format!("GitHub refused to merge it. It says: {said}"))
        }
    }
}

impl Said {
    fn is_same(&self, order: &MergeOrder) -> bool {
        let is_method = order.joins_queue || self.merge_method.as_deref() == Some(method(order));
        is_method
            && self.merge_action.as_deref() == Some(action(order))
            && self.expected_head_sha.as_deref() == Some(&order.commit)
            && self.bypass_rules.unwrap_or_default() == order.skip_requirements
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn order() -> MergeOrder {
        MergeOrder {
            commit: "c1".into(),
            method: MergeMethod::Squash,
            title: Some("Title".into()),
            text: None,
            joins_queue: false,
            skip_requirements: false,
        }
    }

    fn answer(status: u16, body: &Value) -> Result<Merging, HostErrorKind> {
        let reply = Reply { status, headers: BTreeMap::new(), body: body.to_string().into_bytes() };
        progress(&reply, Some(&order())).map_err(|error| error.kind)
    }

    #[test]
    fn rules_are_only_skipped_if_it_says_so() {
        let ordinary = merging(&order());
        let expected = json!({
            "sha": "c1", "merge_action": "direct_merge", "merge_method": "squash", "bypass_rules": false,
            "commit_title": "Title",
        });
        assert_eq!(ordinary, expected);
        let past = merging(&MergeOrder { skip_requirements: true, ..order() });
        assert_eq!(past["bypass_rules"], true);
        let queued = merging(&MergeOrder { joins_queue: true, ..order() });
        assert_eq!(queued, json!({ "sha": "c1", "merge_action": "merge_queue", "bypass_rules": false }));
    }

    #[test]
    fn a_merge_that_is_on_its_way_is_joined_only_if_it_is_the_same() {
        let pending = |bypass: bool, sha: &str| {
            json!({ "status": "pending", "details": {
                "message": "", "uuid": "u", "merge_method": "squash", "merge_action": "direct_merge",
                "expected_head_sha": sha, "bypass_rules": bypass,
            } })
        };
        assert_eq!(answer(202, &pending(false, "c1")), Ok(Merging::Pending("u".into())));
        assert_eq!(answer(409, &pending(false, "c1")), Ok(Merging::Pending("u".into())));
        assert_eq!(answer(409, &pending(true, "c1")), Err(HostErrorKind::Conflict));
        assert_eq!(answer(409, &pending(false, "c2")), Err(HostErrorKind::Conflict));
    }

    #[test]
    fn a_failure_says_what_kind_it_is() {
        let failed = |text| json!({ "status": "failed", "details": { "message": text } });
        assert_eq!(answer(400, &failed("Pull Request is still a draft")), Err(HostErrorKind::Conflict));
        let modified = "Head branch was modified. Review and try the merge again.";
        assert_eq!(answer(400, &failed(modified)), Err(HostErrorKind::Outdated));
        assert_eq!(answer(404, &json!({ "message": "Not Found" })), Err(HostErrorKind::Unsupported));
    }
}
