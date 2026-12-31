use huxflux_pulls::{HostErrorKind, NewPull, PullState};

use crate::{Fault, Place};

fn new(from: &str, line: &str, draft: bool) -> NewPull {
    let (base, title) = ("main".into(), "Add it".into());
    NewPull { from: from.into(), line: line.into(), base, title, text: "Why".into(), draft }
}

pub async fn it_is_opened_once(place: &dyn Place) {
    place.add("me/app", None);
    let made = place.host().open("me/app", &new("me/app", "fix/a", true)).await.result.unwrap();
    assert_eq!((made.state, made.line.as_str(), made.base.as_str()), (PullState::Draft, "fix/a", "main"));
    assert_eq!(made.from.as_deref(), Some("me/app"));
    let again = place.host().open("me/app", &new("me/app", "fix/a", true)).await.result.unwrap();
    assert_eq!(again, made);
    let other = place.host().open("me/app", &new("me/app", "fix/b", false)).await.result.unwrap();
    assert!(other.state == PullState::Open && other.number != made.number);
}

pub async fn a_lost_answer_opens_no_second_one(place: &dyn Place) {
    place.add("me/app", None);
    // Whichever of its requests is the one that opens.
    for after in 0..6 {
        let request = new("me/app", &format!("line-{after}"), false);
        place.fail(after, Fault::Lost);
        if place.host().open("me/app", &request).await.result.is_ok() {
            assert!(after > 0, "it needs a request");
            return;
        }
        let first = place.host().open("me/app", &request).await.result.unwrap();
        assert_eq!(place.host().open("me/app", &request).await.result.unwrap(), first);
        let all = place.host().changes("me/app", None).await.result.unwrap().pulls;
        assert_eq!(all.iter().filter(|pull| pull.line == request.line).count(), 1);
    }
}

pub async fn work_from_a_fork_is_opened_where_it_came_from(place: &dyn Place) {
    place.add("them/app", None);
    place.add("me/copy", Some("them/app"));
    let made = place.host().open("them/app", &new("me/copy", "a", false)).await.result.unwrap();
    assert_eq!(made.from.as_deref(), Some("me/copy"));
    let page = place.host().recognise_pull(&made.url);
    assert_eq!(page, Some(("them/app".into(), made.number)));
}

/// A place refuses the line `nothing`, because it has no commits.
pub async fn a_refusal_says_why(place: &dyn Place) {
    place.add("me/app", None);
    let error = place.host().open("me/app", &new("me/app", "nothing", false)).await.result.unwrap_err();
    assert_eq!(error.kind, HostErrorKind::Conflict);
    assert!(error.message.contains("nothing"), "the host's own words: {}", error.message);
}
