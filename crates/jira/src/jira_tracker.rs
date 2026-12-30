use huxflux_store::Clock;
use huxflux_trackers::{
    Access, Answer, Filter, IssueComment, IssueState, Issues, Page, Person, Reply, Target, Tracker,
    TrackerError, TrackerErrorKind, TrackerInfo, Wire, find_key, pick,
};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use crate::{
    jira_answers::{self as answers, why},
    jira_documents, jira_queries,
};

const API: [&str; 3] = ["rest", "api", "3"];

pub struct Jira {
    wire: Wire,
}

impl Jira {
    pub fn new(clock: Clock) -> huxflux_kernel::Result<Self> {
        Ok(Self::with_wire(Wire::new(clock)?))
    }

    /// For tests.
    pub fn with_wire(wire: Wire) -> Self {
        Self { wire }
    }

    async fn send(
        &self,
        access: &Access,
        method: Method,
        path: &[&str],
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Reply, TrackerError> {
        let mut address = page(access, &[&API, path].concat())?;
        if !query.is_empty() {
            address.query_pairs_mut().extend_pairs(query);
        }
        let account = access.account.as_deref().unwrap_or_default();
        let request = self.wire.client.request(method, address);
        let request =
            request.basic_auth(account, Some(access.key.reveal())).header("accept", "application/json");
        let request = body.iter().fold(request, reqwest::RequestBuilder::json);
        let reply = self.wire.send(request).await?;
        self.wire.check(&reply, why(&reply.body).as_deref())?;
        Ok(reply)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        access: &Access,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, TrackerError> {
        self.send(access, Method::GET, path, query, None).await?.read()
    }

    async fn post<T: DeserializeOwned>(
        &self,
        access: &Access,
        path: &[&str],
        body: Value,
    ) -> Result<T, TrackerError> {
        self.send(access, Method::POST, path, &[], Some(body)).await?.read()
    }

    async fn moved(&self, access: &Access, issue: &str, to: &Target) -> Result<IssueState, TrackerError> {
        let path = ["issue", issue, "transitions"];
        let options: answers::Transitions = self.get(access, &path, &[]).await?;
        let (state, id) = pick(&options.states(), to)?.clone();
        self.send(access, Method::POST, &path, &[], Some(json!({ "transition": { "id": id } }))).await?;
        Ok(state)
    }
}

/// An address below the user's own.
fn page(access: &Access, path: &[&str]) -> Result<Url, TrackerError> {
    let wrong =
        || TrackerError { kind: TrackerErrorKind::Refused, message: "The address is missing.".into() };
    let mut address = access.address.clone().ok_or_else(wrong)?;
    address.path_segments_mut().map_err(|()| wrong())?.pop_if_empty().extend(path);
    Ok(address)
}

/// It only says how much is left once that is nothing.
fn answer<T>(result: Result<T, TrackerError>) -> Answer<T> {
    Answer { result, used: None }
}

#[async_trait::async_trait]
impl Tracker for Jira {
    fn describe(&self) -> TrackerInfo {
        TrackerInfo { id: "jira", name: "Jira", needs_address: true, needs_account: true }
    }

    fn recognise(&self, access: &Access, address: &Url) -> Option<String> {
        if access.address.as_ref()?.origin() != address.origin() {
            return None;
        }
        // On a board, the open issue is in the query.
        let open = address.query_pairs().find(|(name, _)| name == "selectedIssue").map(|(_, key)| key);
        if let Some(key) = open {
            return find_key(&key);
        }
        let mut path: Vec<_> = address.path_segments()?.filter(|part| !part.is_empty()).collect();
        let key = path.pop()?;
        if path.pop()? == "browse" { find_key(key) } else { None }
    }

    async fn person(&self, access: &Access) -> Answer<Person> {
        let user = self.get::<answers::User>(access, &["myself"], &[]).await;
        answer(user.map(|user| Person { id: user.account_id, name: user.display_name }))
    }

    async fn issues(&self, access: &Access, ids: &[String]) -> Answer<Issues> {
        let body = json!({ "issueIdsOrKeys": ids, "fields": answers::Read::FIELDS });
        let fetched = self.post::<answers::Fetched>(access, &["issue", "bulkfetch"], body).await;
        answer(fetched.and_then(|fetched| {
            let failed = fetched.failed();
            Ok(Issues { found: read(access, fetched.issues)?, failed })
        }))
    }

    async fn matching(
        &self,
        access: &Access,
        filters: &[Filter],
        changed_within_ms: Option<i64>,
        page: Option<&str>,
    ) -> Answer<Page> {
        let mut body = json!({
            "jql": jira_queries::matching(filters, changed_within_ms),
            "fields": answers::Read::FIELDS,
            "maxResults": 50,
        });
        if let (Some(page), Some(body)) = (page, body.as_object_mut()) {
            body.insert("nextPageToken".into(), page.into());
        }
        let searched = self.post::<answers::Searched>(access, &["search", "jql"], body).await;
        answer(searched.and_then(|searched| {
            Ok(Page { issues: read(access, searched.issues)?, next: searched.next_page_token })
        }))
    }

    async fn comments(&self, access: &Access, issue: &str) -> Answer<Vec<IssueComment>> {
        let query = [("orderBy", "-created"), ("maxResults", "50")];
        let read = self.get::<answers::Comments>(access, &["issue", issue, "comment"], &query).await;
        let me = access.person.as_deref();
        answer(read.map(|read| read.comments.into_iter().map(|comment| comment.read(me)).collect()))
    }

    async fn move_issue(&self, access: &Access, issue: &str, to: &Target) -> Answer<IssueState> {
        answer(self.moved(access, issue, to).await)
    }

    /// It has no way to refuse a repeat, so the hub looks before it sends one again.
    async fn comment(&self, access: &Access, issue: &str, _: &str, text: &str) -> Answer<String> {
        let body = json!({ "body": jira_documents::write(text) });
        let sent = self.post::<answers::Sent>(access, &["issue", issue, "comment"], body).await;
        answer(sent.map(|sent| sent.id))
    }
}

fn read(access: &Access, issues: Vec<answers::Read>) -> Result<Vec<huxflux_trackers::Issue>, TrackerError> {
    let me = access.person.as_deref();
    let base = page(access, &["browse"])?;
    let page = |key: &str| {
        let mut page = base.clone();
        if let Ok(mut path) = page.path_segments_mut() {
            path.push(key);
        }
        page
    };
    Ok(issues.into_iter().map(|read| read.issue(&page, me)).collect())
}
