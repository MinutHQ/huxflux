use huxflux_pulls::{
    Answer, Changes, CodeHost, Description, Details, FoundRepository, HostError, HostErrorKind, Merge,
    Mergeable, PullState, Reason, Request, Summary,
};

/// Has pull requests with conflicts, and lists none because the sign-in has expired.
pub(crate) struct Host;

#[async_trait::async_trait]
impl CodeHost for Host {
    fn describe(&self) -> Description {
        Description {
            id: "code.example".into(),
            name: "Example".into(),
            pull: "change request".into(),
            capabilities: Vec::new(),
        }
    }

    fn recognise(&self, _: &str) -> Option<String> {
        None
    }

    fn recognise_pull(&self, address: &str) -> Option<(String, u64)> {
        Some(("me/app".into(), address.strip_prefix("https://code.example/")?.parse().ok()?))
    }

    fn limit_of(&self, _: Request) -> &'static str {
        "all"
    }

    async fn repository(&self, _: &str) -> Answer<FoundRepository> {
        signed_out()
    }

    async fn changes(&self, _: &str, _: Option<&str>) -> Answer<Changes> {
        signed_out()
    }

    async fn details(&self, _: &str, numbers: &[u64]) -> Answer<Vec<Details>> {
        Answer { result: Ok(numbers.iter().copied().map(details).collect()), used: None }
    }
}

fn signed_out<T>() -> Answer<T> {
    let error = HostError { kind: HostErrorKind::NotSignedIn, message: "Sign in again.".into() };
    Answer { result: Err(error), used: None }
}

fn details(number: u64) -> Details {
    let summary = Summary {
        number,
        url: String::new(),
        title: "Change".into(),
        state: PullState::Open,
        author: "me".into(),
        from: None,
        line: "line".into(),
        commit: "c".into(),
        base: "main".into(),
        created_at_ms: 0,
        updated_at_ms: 0,
        closed_at_ms: None,
        lines: None,
    };
    let merge =
        Merge { mergeable: Mergeable::No, reasons: vec![Reason::Conflicts], note: None, is_queued: false };
    let (checks, reviews, threads, comments) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    Details { summary, merge, checks, reviews, review_requests: Vec::new(), threads, comments }
}
