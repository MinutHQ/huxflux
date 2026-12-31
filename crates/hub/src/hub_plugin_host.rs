//! A code host whose requests a plugin sends. The rules stay in `pulls`, as for every other host.

use std::time::Duration;

use huxflux_plugins::{CodeHostEntry, Fault, Manifest, PluginId, Plugins};
use huxflux_pulls::{
    Answer, Changes, CodeHost, Description, Details, FoundRepository, HostCapability, HostError,
    HostErrorKind, MergeOrder, MergeState, Merging, NewPull, Request, Summary,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use url::Url;

use crate::hub_code_hosts::{published_to, repository_at};

const PATIENCE: Duration = Duration::from_mins(1);

/// The code host that a plugin adds.
pub struct PluginHost {
    id: PluginId,
    about: CodeHostEntry,
    plugins: Plugins,
}

/// What a plugin answers with. `used` says how much of a limit is left, if it knows.
#[derive(Deserialize)]
struct Said {
    result: Value,
    used: Option<huxflux_kernel::Used>,
}

impl PluginHost {
    /// `None` if it adds none.
    pub fn new(manifest: &Manifest, plugins: &Plugins) -> Option<Self> {
        let about = manifest.code_host.clone()?;
        Some(Self { id: manifest.id.clone(), about, plugins: plugins.clone() })
    }

    /// A plugin made before there was this question has never heard of it.
    async fn ask_if<T: DeserializeOwned>(
        &self,
        needed: HostCapability,
        method: &str,
        params: Value,
    ) -> Answer<T> {
        if capabilities(&self.about).contains(&needed) {
            return self.ask(method, params).await;
        }
        let message = format!("{} can't do this from here.", self.about.name);
        Answer { result: Err(HostError { kind: HostErrorKind::Unsupported, message }), used: None }
    }

    async fn ask<T: DeserializeOwned>(&self, method: &str, params: Value) -> Answer<T> {
        let answered = self.plugins.request(&self.id, &format!("code_host/{method}"), params, PATIENCE).await;
        let Said { result, used } = match answered.map(serde_json::from_value) {
            Ok(Ok(said)) => said,
            Ok(Err(error)) => return broken(&error.to_string(), None),
            Err(fault) => return refused(&fault),
        };
        if !has_only_web_links(&result) {
            return broken("a link isn't a web address", used);
        }
        match serde_json::from_value(result) {
            Ok(result) => Answer { result: Ok(result), used },
            Err(error) => broken(&error.to_string(), used),
        }
    }
}

fn capabilities(about: &CodeHostEntry) -> Vec<HostCapability> {
    let all = [
        (about.can_open, HostCapability::Open),
        (about.can_open && about.has_drafts, HostCapability::Draft),
        (about.can_set_draft, HostCapability::SetDraft),
        (about.can_ask_reviewers, HostCapability::AskReviewers),
        (about.can_merge, HostCapability::Merge),
        (about.can_merge && about.can_skip_requirements, HostCapability::MergePastRequirements),
        (about.can_delete_line, HostCapability::DeleteLine),
    ];
    all.into_iter().filter(|(can, _)| *can).map(|(_, what)| what).collect()
}

fn broken<T>(problem: &str, used: Option<huxflux_kernel::Used>) -> Answer<T> {
    let message = format!("The plugin's answer can't be used: {problem}.");
    Answer { result: Err(HostError { kind: HostErrorKind::Unavailable, message }), used }
}

fn refused<T>(fault: &Fault) -> Answer<T> {
    let Fault::Refused { message, data, .. } = fault else {
        let error = HostError { kind: HostErrorKind::Unavailable, message: fault.text() };
        return Answer { result: Err(error), used: None };
    };
    let kind = match data.get("kind").and_then(Value::as_str).unwrap_or_default() {
        "not_found" => HostErrorKind::NotFound,
        "not_signed_in" => HostErrorKind::NotSignedIn,
        "not_allowed" => HostErrorKind::NotAllowed,
        "rate_limited" => {
            HostErrorKind::RateLimited { until_ms: data.get("until_ms").and_then(Value::as_i64) }
        }
        "unsupported" => HostErrorKind::Unsupported,
        "conflict" => HostErrorKind::Conflict,
        "newer_commit" => HostErrorKind::Outdated,
        _ => HostErrorKind::Unavailable,
    };
    let used = data.get("used").and_then(|used| serde_json::from_value(used.clone()).ok());
    Answer { result: Err(HostError { kind, message: message.clone() }), used }
}

/// Apps open these, and one such as `javascript:` would run something there.
fn has_only_web_links(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().all(has_only_web_links),
        Value::Object(fields) => fields.iter().all(|(name, value)| match value.as_str() {
            Some(text) if name == "url" => text.starts_with("https://") || text.starts_with("http://"),
            _ => has_only_web_links(value),
        }),
        _ => true,
    }
}

/// It becomes a part of the address of requests, so nothing else may get in.
fn is_repository(name: &str) -> bool {
    let is_part = |part: &str| {
        let is_word = |one: char| one.is_ascii_alphanumeric() || matches!(one, '-' | '_' | '.');
        !part.is_empty() && part.chars().all(is_word) && !part.chars().all(|one| one == '.')
    };
    name.contains('/') && name.split('/').all(is_part)
}

/// Work can be published to the same address as the host's pages, or by SSH, which has a port of its own and no path.
fn recognise(about: &CodeHostEntry, address: &str) -> Option<String> {
    let web = Url::parse(address.trim()).ok().filter(|url| matches!(url.scheme(), "http" | "https"));
    let repository = if let Some(url) = web {
        repository_at(about.address.path_of(&url)?).to_owned()
    } else {
        let (name, repository) = published_to(address)?;
        (name == about.address.name()).then_some(repository)?
    };
    is_repository(&repository).then_some(repository)
}

fn recognise_pull(about: &CodeHostEntry, address: &str) -> Option<(String, u64)> {
    let url = Url::parse(address.trim()).ok()?;
    let (before, rest) = about.pull_path.split_once("{repository}")?;
    let (between, _) = rest.split_once("{number}")?;
    let (repository, rest) = about.address.path_of(&url)?.strip_prefix(before)?.split_once(between)?;
    let (number, _) = rest.split_once('/').unwrap_or((rest, ""));
    is_repository(repository).then_some((repository.into(), number.parse().ok()?))
}

#[async_trait::async_trait]
impl CodeHost for PluginHost {
    fn describe(&self) -> Description {
        let CodeHostEntry { address, name, pull, .. } = self.about.clone();
        Description { id: address.id(), name, pull, capabilities: capabilities(&self.about) }
    }

    fn recognise(&self, address: &str) -> Option<String> {
        recognise(&self.about, address)
    }

    fn recognise_pull(&self, address: &str) -> Option<(String, u64)> {
        recognise_pull(&self.about, address)
    }

    fn details_at_once(&self) -> usize {
        self.about.details_at_once
    }

    fn limit_of(&self, _: Request) -> &'static str {
        "requests"
    }

    async fn repository(&self, name: &str) -> Answer<FoundRepository> {
        self.ask("repository", json!({ "repository": name })).await
    }

    async fn open(&self, repository: &str, new: &NewPull) -> Answer<Summary> {
        self.ask_if(HostCapability::Open, "open", json!({ "repository": repository, "pull": new })).await
    }

    async fn set_draft(&self, repository: &str, number: u64, is_draft: bool) -> Answer<Summary> {
        let params = json!({ "repository": repository, "number": number, "draft": is_draft });
        self.ask_if(HostCapability::SetDraft, "set_draft", params).await
    }

    async fn ask_reviewers(&self, repository: &str, number: u64, names: &[String]) -> Answer<()> {
        let params = json!({ "repository": repository, "number": number, "names": names });
        self.ask_if(HostCapability::AskReviewers, "ask_reviewers", params).await
    }

    async fn merge_state(&self, repository: &str, number: u64) -> Answer<MergeState> {
        let params = json!({ "repository": repository, "number": number });
        self.ask_if(HostCapability::Merge, "merge_state", params).await
    }

    async fn merge(&self, repository: &str, number: u64, order: &MergeOrder) -> Answer<Merging> {
        let needed = if order.skip_requirements {
            HostCapability::MergePastRequirements
        } else {
            HostCapability::Merge
        };
        let params = json!({ "repository": repository, "number": number, "order": order });
        self.ask_if(needed, "merge", params).await
    }

    async fn merging(&self, repository: &str, number: u64, ticket: &str) -> Answer<Merging> {
        let params = json!({ "repository": repository, "number": number, "ticket": ticket });
        self.ask_if(HostCapability::Merge, "merging", params).await
    }

    async fn delete_line(&self, repository: &str, line: &str, commit: &str) -> Answer<()> {
        let params = json!({ "repository": repository, "line": line, "commit": commit });
        self.ask_if(HostCapability::DeleteLine, "delete_line", params).await
    }

    async fn changes(&self, repository: &str, cursor: Option<&str>) -> Answer<Changes> {
        self.ask("changes", json!({ "repository": repository, "cursor": cursor })).await
    }

    async fn details(&self, repository: &str, numbers: &[u64]) -> Answer<Vec<Details>> {
        self.ask("details", json!({ "repository": repository, "numbers": numbers })).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(pull_path: &str) -> CodeHostEntry {
        CodeHostEntry {
            address: "https://code.example.com".parse().unwrap(),
            self_hosted: true,
            name: "Code".into(),
            pull: "merge request".into(),
            pull_path: pull_path.into(),
            can_open: true,
            has_drafts: false,
            can_set_draft: false,
            can_ask_reviewers: false,
            can_merge: false,
            can_skip_requirements: false,
            can_delete_line: false,
            details_at_once: 20,
        }
    }

    #[test]
    fn a_page_is_recognised_by_the_path_in_the_manifest() {
        let about = about("/{repository}/-/merge_requests/{number}");
        let page = |address: &str| recognise_pull(&about, address);
        let found = Some(("group/part/app".to_owned(), 12));
        assert_eq!(page("https://code.example.com/group/part/app/-/merge_requests/12"), found);
        assert_eq!(page("https://code.example.com/group/part/app/-/merge_requests/12/diffs?a=1#b"), found);
        for address in [
            "https://other.example.com/group/app/-/merge_requests/12",
            "https://code.example.com/group/app/-/merge_requests/x",
            "https://code.example.com/group/app/-/issues/12",
            "https://code.example.com/../app/-/merge_requests/12",
            "https://code.example.com/a%3Fb/app/-/merge_requests/12",
            "ftp://code.example.com/group/app/-/merge_requests/12",
        ] {
            assert_eq!(page(address), None, "{address}");
        }
    }

    #[test]
    fn work_is_found_in_a_code_host_of_the_users_own() {
        let mut about = about("/{repository}/-/merge_requests/{number}");
        about.address = "https://code.my.lan:8443/git".parse().unwrap();
        for address in [
            "https://code.my.lan:8443/git/group/part/app.git",
            "https://me:secret@code.my.lan:8443/git/group/part/app",
            "git@code.my.lan:group/part/app.git",
            "ssh://git@code.my.lan:2222/group/part/app.git",
        ] {
            assert_eq!(recognise(&about, address).as_deref(), Some("group/part/app"), "{address}");
        }
        for address in [
            "https://code.my.lan/group/app",
            "https://code.my.lan:8443/group/app",
            "https://code.my.lan:8443/git/app",
            "git@other.my.lan:group/app.git",
            "ssh://git@code.my.lan/group/../app",
        ] {
            assert_eq!(recognise(&about, address), None, "{address}");
        }
        let page = "https://code.my.lan:8443/git/group/app/-/merge_requests/3";
        assert_eq!(recognise_pull(&about, page), Some(("group/app".into(), 3)));
    }

    #[test]
    fn a_host_can_do_what_its_manifest_says() {
        let mut about = about("/{repository}/pull/{number}");
        assert_eq!(capabilities(&about), [HostCapability::Open]);
        about.can_skip_requirements = true;
        assert_eq!(capabilities(&about), [HostCapability::Open], "it takes a merge to go past anything");
        about.can_merge = true;
        let all = [HostCapability::Open, HostCapability::Merge, HostCapability::MergePastRequirements];
        assert_eq!(capabilities(&about), all);
    }

    #[test]
    fn only_web_links_reach_the_apps() {
        assert!(has_only_web_links(&json!([{ "url": "https://a.b/c", "more": { "url": null } }])));
        assert!(!has_only_web_links(&json!([{ "comments": [{ "url": "javascript:alert(1)" }] }])));
    }

    #[test]
    fn refusals_keep_their_kind() {
        let data = json!({ "kind": "rate_limited", "until_ms": 5 });
        let answer = refused::<()>(&Fault::Refused { code: 1, message: "Wait.".into(), data });
        let error = answer.result.unwrap_err();
        assert_eq!(error.kind, HostErrorKind::RateLimited { until_ms: Some(5) });
        let lost = refused::<()>(&Fault::Lost).result.unwrap_err();
        assert_eq!(lost.kind, HostErrorKind::Unavailable);
    }
}
