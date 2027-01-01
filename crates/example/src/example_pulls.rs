//! Fills in what the story doesn't say about a pull request.

use serde_json::{Value, json};

/// `checks` and `reviews` are maps from names to states there, and everything else is as in the API.
pub(crate) fn complete(repository: &str, short: &Value, now_ms: i64) -> Value {
    let text = |name: &str| short.get(name).cloned();
    let number = short["number"].as_u64().unwrap_or(1);
    let state = text("state").unwrap_or_else(|| "open".into());
    let commit = format!("{number:040x}");
    let closed_at = (state == "merged" || state == "closed").then_some(now_ms);
    let repository = format!("lantern/{repository}");
    let checks = short["checks"].as_object().into_iter().flatten().map(
        |(name, state)| json!({ "name": name, "commit": commit, "state": state, "url": null, "note": null }),
    );
    let reviews = short["reviews"].as_object().into_iter().flatten().map(|(name, state)| {
        json!({
            "id": name,
            "author": { "name": name, "is_own": false, "is_trusted": true },
            "state": state,
            "text": if state == "approved" { "Nice and small." } else { "Please look at my comments." },
            "url": format!("https://code.example/{repository}/pull/{number}#{name}"),
            "at_ms": now_ms,
        })
    });
    json!({
        "summary": {
            "number": number,
            "url": format!("https://code.example/{repository}/pull/{number}"),
            "title": text("title"),
            "state": state,
            "author": "robin",
            "from": repository,
            "line": text("line").unwrap_or_else(|| format!("change-{number}").into()),
            "commit": commit,
            "base": "main",
            "created_at_ms": now_ms,
            "updated_at_ms": now_ms,
            "closed_at_ms": closed_at,
        },
        "merge": {
            "mergeable": text("mergeable").unwrap_or_else(|| "yes".into()),
            "reasons": text("reasons").unwrap_or_else(|| json!([])),
            "note": null,
            "is_queued": false,
        },
        "checks": checks.collect::<Vec<_>>(),
        "reviews": reviews.collect::<Vec<_>>(),
        "threads": text("threads").unwrap_or_else(|| json!([])),
        "comments": text("comments").unwrap_or_else(|| json!([])),
    })
}
