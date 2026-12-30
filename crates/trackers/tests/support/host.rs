use huxflux_pulls::{
    Answer, Changes, CodeHost, Description, Details, FoundRepository, Merge, Mergeable, PullState, Request,
    Summary,
};

/// Its only pull request is the one that the test links.
pub(crate) struct Host;

fn answer<T>(value: T) -> Answer<T> {
    Answer { result: Ok(value), used: None }
}

#[async_trait::async_trait]
impl CodeHost for Host {
    fn describe(&self) -> Description {
        Description {
            id: "code.example.com".into(),
            name: "Code".into(),
            pull: "pull request".into(),
            capabilities: Vec::new(),
        }
    }

    fn recognise(&self, _: &str) -> Option<String> {
        None
    }

    fn recognise_pull(&self, _: &str) -> Option<(String, u64)> {
        None
    }

    fn limit_of(&self, _: Request) -> &'static str {
        "all"
    }

    async fn repository(&self, name: &str) -> Answer<FoundRepository> {
        answer(FoundRepository { name: name.into(), parent: None, main_line: "main".into() })
    }

    async fn changes(&self, _: &str, _: Option<&str>) -> Answer<Changes> {
        answer(Changes { pulls: Vec::new(), cursor: "1".into(), is_complete: true })
    }

    async fn details(&self, _: &str, numbers: &[u64]) -> Answer<Vec<Details>> {
        let details = |number: &u64| Details {
            summary: Summary {
                number: *number,
                url: format!("https://code.example.com/me/app/{number}"),
                title: "Work".into(),
                state: PullState::Open,
                author: "me".into(),
                from: None,
                line: "work".into(),
                commit: "1".into(),
                base: "main".into(),
                created_at_ms: 0,
                updated_at_ms: 0,
                closed_at_ms: None,
            },
            merge: Merge { mergeable: Mergeable::Unknown, reasons: Vec::new(), note: None },
            checks: Vec::new(),
            reviews: Vec::new(),
            threads: Vec::new(),
            comments: Vec::new(),
        };
        answer(numbers.iter().map(details).collect())
    }
}
