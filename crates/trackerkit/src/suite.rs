//! What every issue tracker has to do. Each runs these against a server that speaks its API.

use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use huxflux_store::Clock;
use huxflux_tasks::Progress;
use huxflux_trackers::{
    Access, Filter, Issue, IssueComment, IssueState, Target, Tracker, TrackerErrorKind, Wire,
};

use crate::{Answered, Asked, FakeService, Fault};

pub const ME: &str = "user-me";
pub const KEY: &str = "secret-key";

/// What the server knows. Its adapter's tests translate.
#[derive(Default)]
pub struct Board {
    pub issues: Vec<Issue>,
    pub comments: Vec<(String, IssueComment)>,
    /// The states of every issue, with their IDs, in an unhelpful order.
    pub states: Vec<(IssueState, String)>,
    /// How many issues are on a page.
    pub page: usize,
}

#[derive(Clone)]
pub struct Shared(Arc<Mutex<Board>>);

impl Shared {
    pub fn board(&self) -> MutexGuard<'_, Board> {
        self.0.lock().unwrap()
    }
}

impl Board {
    pub fn issue(&mut self, id: &str) -> Option<&mut Issue> {
        self.issues.iter_mut().find(|issue| issue.id == id || issue.key == id)
    }

    pub fn move_to(&mut self, id: &str, state: &str) -> Option<IssueState> {
        let state = self.states.iter().find(|(_, known)| known == state).map(|(state, _)| state.clone())?;
        self.issue(id)?.state = state.clone();
        Some(state)
    }

    /// The issues of one page, and the next page.
    pub fn paged(&self, found: Vec<Issue>, page: Option<&str>) -> (Vec<Issue>, Option<String>) {
        let start: usize = page.map_or(0, |page| page.parse().unwrap());
        let end = start + self.page;
        let next = (end < found.len()).then(|| end.to_string());
        (found.into_iter().skip(start).take(self.page).collect(), next)
    }
}

pub type Connect = fn(&FakeService, Wire) -> (Box<dyn Tracker>, Access);

pub struct Place {
    pub tracker: Box<dyn Tracker>,
    pub access: Access,
    pub service: FakeService,
    pub board: Shared,
    pub clock: Clock,
}

pub fn state(name: &str, progress: Progress) -> IssueState {
    IssueState { name: name.into(), progress }
}

fn issue(number: usize) -> Issue {
    Issue {
        id: format!("id-{number}"),
        key: format!("WEB-{number}"),
        url: String::new(),
        title: format!("Issue {number}"),
        text: "It fails.\n\nOn Mondays.".into(),
        state: state("Todo", Progress::Open),
        priority: Some("High".into()),
        labels: vec!["agent".into()],
        projects: vec!["WEB".into(), "Website".into()],
        is_mine: number == 1,
        version: "2026-01-01T00:00:00.000Z".into(),
    }
}

impl Place {
    /// `connect` makes the tracker, which gives up after a moment.
    pub async fn new(answer: fn(&mut Board, &Asked) -> Answered, connect: Connect) -> Self {
        let clock = Clock::stopped_at("2026-01-01T00:00:00Z".parse().unwrap());
        let states = [
            ("Ideas", Progress::Open),
            ("Todo", Progress::Open),
            ("Doing", Progress::Started),
            ("In review", Progress::Started),
            ("Done", Progress::Done),
        ];
        let states = states.into_iter().enumerate();
        let states = states.map(|(id, (name, progress))| (state(name, progress), format!("state-{id}")));
        let board = Board {
            issues: (1..=3).map(issue).collect(),
            comments: Vec::new(),
            states: states.collect(),
            page: 2,
        };
        let board = Shared(Arc::new(Mutex::new(board)));
        let known = board.clone();
        let service = FakeService::start(move |asked| answer(&mut known.board(), asked)).await;
        let wire = Wire::with_longest(clock.clone(), Duration::from_millis(300)).unwrap();
        let (tracker, access) = connect(&service, wire);
        Self { tracker, access, service, board, clock }
    }

    async fn read(&self, id: &str) -> Vec<Issue> {
        self.tracker.issues(&self.access, &[id.to_owned()]).await.result.unwrap().found
    }
}

pub async fn the_key_says_who_it_belongs_to(place: Place) {
    let person = place.tracker.person(&place.access).await.result.unwrap();
    assert_eq!((person.id.as_str(), person.name.as_str()), (ME, "Me"));
}

pub async fn issues_are_read_together_by_id_or_key(place: Place) {
    let ids = ["id-1", "WEB-2", "id-9"].map(str::to_owned);
    let mut read = place.tracker.issues(&place.access, &ids).await.result.unwrap();
    read.found.sort_by(|one, other| one.key.cmp(&other.key));
    assert_eq!(read.found.len(), 2, "the third one is missing");
    assert_eq!(place.service.asked().len(), 1);
    let found = read.found.first().unwrap();
    let (url, version, projects) = (found.url.clone(), found.version.clone(), found.projects.clone());
    let expected = Issue { url, version, projects, ..issue(1) };
    assert_eq!(*found, expected);
    assert!(issue(1).projects.iter().all(|name| found.projects.contains(name)));
    let recognised = place.tracker.recognise(&place.access, &found.url.parse().unwrap());
    assert_eq!(recognised.as_deref(), Some("WEB-1"), "its own address");
    let other = "https://other.example.com/issue/WEB-1".parse().unwrap();
    assert_eq!(place.tracker.recognise(&place.access, &other), None);
}

pub async fn every_change_gives_another_version(place: Place) {
    let first = place.read("id-1").await.pop().unwrap().version;
    assert_eq!(place.read("id-1").await.pop().unwrap().version, first);
    place.board.board().issue("id-1").unwrap().version = "2026-01-01T00:00:01.000Z".into();
    assert_ne!(place.read("id-1").await.pop().unwrap().version, first);
}

pub async fn an_issue_moves_to_a_state_that_fits(place: Place) {
    let go = async |progress, name: Option<&str>| {
        let target = Target { progress, name: name.map(Into::into) };
        place.tracker.move_issue(&place.access, "id-1", &target).await.result
    };
    assert_eq!(go(Progress::Started, None).await, Ok(state("Doing", Progress::Started)));
    assert_eq!(go(Progress::Done, Some("in review")).await, Ok(state("In review", Progress::Started)));
    assert_eq!(place.read("id-1").await.pop().unwrap().state.name, "In review");
    place.service.asked();
    let error = go(Progress::Done, Some("Shipped")).await.unwrap_err();
    assert_eq!(error.kind, TrackerErrorKind::Refused);
    assert_eq!(place.service.asked().len(), 1, "nothing was changed");
}

pub async fn a_comment_reads_as_it_was_written(place: Place) {
    let theirs = IssueComment {
        id: "comment-0".into(),
        author: "Ann".into(),
        is_own: false,
        text: "Is it *urgent*?".into(),
        at_ms: 1_767_225_600_000,
    };
    place.board.board().comments.push(("id-1".into(), theirs.clone()));
    let text = "Done:\n\nhttps://example.com/1 {code} [~ann]";
    let once = "0199a1b2-c3d4-4e5f-8a6b-7c8d9e0f1a2b";
    let id = place.tracker.comment(&place.access, "id-1", once, text).await.result.unwrap();
    let comments = place.tracker.comments(&place.access, "id-1").await.result.unwrap();
    assert!(comments.contains(&theirs), "{comments:?}");
    let own = comments.iter().find(|comment| comment.id == id).unwrap();
    assert_eq!((own.text.as_str(), own.is_own, own.author.as_str()), (text, true, "Me"));
}

pub async fn a_filter_finds_unfinished_issues_page_by_page(place: Place) {
    place.board.board().issues.push(Issue { state: state("Done", Progress::Done), ..issue(4) });
    place.board.board().issues.push(Issue { labels: Vec::new(), ..issue(5) });
    let find = async |filter: Filter, within, page: Option<&str>| {
        let found = place.tracker.matching(&place.access, &[filter], within, page).await.result.unwrap();
        (found.issues.into_iter().map(|issue| issue.key).collect::<Vec<_>>(), found.next)
    };
    let labelled =
        || Filter { project: Some("Website".into()), label: Some("agent".into()), ..Filter::default() };
    let (first, next) = find(labelled(), None, None).await;
    assert_eq!(first, ["WEB-1", "WEB-2"]);
    assert_eq!(find(labelled(), None, next.as_deref()).await, (vec!["WEB-3".into()], None));
    let mine = Filter { assigned_to_me: true, ..Filter::default() };
    assert_eq!(find(mine, None, None).await, (vec!["WEB-1".into()], None));
    // The server's clock is at the start of 2026, when all of them were changed.
    assert_eq!(find(labelled(), Some(60_000), None).await.0.len(), 2);
}

pub async fn failures_say_what_is_wrong(place: Place) {
    let later = place.clock.now().as_millisecond() + 90_000;
    let no_header = || ("", String::new());
    for (fault, expected) in [
        (Fault::Status(401, no_header()), TrackerErrorKind::NotSignedIn),
        (Fault::Status(403, no_header()), TrackerErrorKind::NotAllowed),
        (Fault::Status(404, no_header()), TrackerErrorKind::NotFound),
        (Fault::Status(400, no_header()), TrackerErrorKind::Refused),
        (
            Fault::Status(429, ("retry-after", "90".into())),
            TrackerErrorKind::RateLimited { until_ms: Some(later) },
        ),
        (Fault::Status(429, no_header()), TrackerErrorKind::RateLimited { until_ms: None }),
        (Fault::Status(500, no_header()), TrackerErrorKind::Unavailable),
        (Fault::Page, TrackerErrorKind::Unavailable),
        (Fault::Silence, TrackerErrorKind::Unavailable),
    ] {
        place.service.fail(fault.clone());
        let error = place.tracker.issues(&place.access, &["id-1".into()]).await.result.unwrap_err();
        assert_eq!(error.kind, expected, "{fault:?}");
        assert!(!error.message.is_empty() && !error.message.contains(KEY), "{error:?}");
    }
}

pub async fn the_key_never_goes_to_another_address(place: Place) {
    let other = FakeService::start(|_| (200, Vec::new(), serde_json::json!({}))).await;
    place.service.fail(Fault::Status(302, ("location", other.address.to_string())));
    let answer = place.tracker.issues(&place.access, &["id-1".into()]).await;
    assert_eq!(answer.result.unwrap_err().kind, TrackerErrorKind::Unavailable);
    assert!(other.asked().is_empty());
    let asked = place.service.asked().pop().unwrap();
    assert!(!asked.path.contains(KEY) && !asked.query.values().any(|value| value.contains(KEY)));
}

/// Runs them all against the places that `$place` makes.
#[macro_export]
macro_rules! issue_tracker_suite {
    ($place:path) => {
        $crate::issue_tracker_suite!($place:
            the_key_says_who_it_belongs_to,
            issues_are_read_together_by_id_or_key,
            every_change_gives_another_version,
            an_issue_moves_to_a_state_that_fits,
            a_comment_reads_as_it_was_written,
            a_filter_finds_unfinished_issues_page_by_page,
            failures_say_what_is_wrong,
            the_key_never_goes_to_another_address,
        );
    };
    ($place:path: $($name:ident,)*) => {
        $(#[tokio::test]
        async fn $name() {
            $crate::suite::$name($place().await).await;
        })*
    };
}
