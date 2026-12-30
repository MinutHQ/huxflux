use huxflux_pulls::NewPull;
use serde_json::{Value, json};
use url::form_urlencoded::Serializer;

/// GitHub wants to know whose branch it is.
fn head(new: &NewPull) -> String {
    format!("{}:{}", new.from.split('/').next().unwrap_or_default(), new.line)
}

/// What to send to open it.
pub(crate) fn opening(repository: &str, new: &NewPull) -> Value {
    let mut content = json!({
        "title": new.title, "body": new.text, "head": head(new), "base": new.base, "draft": new.draft,
    });
    if new.from != repository
        && let Some(fields) = content.as_object_mut()
    {
        // Tells a fork by the same owner apart.
        fields.insert("head_repo".into(), new.from.split('/').nth(1).into());
    }
    content
}

/// The open ones for the same lines.
pub(crate) fn open_from(repository: &str, new: &NewPull) -> String {
    let query = Serializer::new(String::new())
        .extend_pairs([("state", "open"), ("head", &head(new)), ("base", &new.base)])
        .finish();
    format!("repos/{repository}/pulls?{query}")
}
