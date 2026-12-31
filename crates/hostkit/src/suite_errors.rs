use std::time::Duration;

use huxflux_pulls::HostErrorKind;

use crate::{Fault, Place, pull};

pub async fn it_waits_as_long_as_it_is_told(place: &dyn Place) {
    place.add("me/app", None);
    let ask = async || place.host().changes("me/app", None).await.result.unwrap_err().kind;
    place.fail(0, Fault::Limited(Some(90)));
    let asked_at_ms = place.asked_at_ms();
    let HostErrorKind::RateLimited { until_ms: Some(until_ms) } = ask().await else {
        assert_eq!(None, Some("a time to try again"));
        return;
    };
    // The connection can have a clock of its own.
    assert!((85_000..100_000).contains(&(until_ms - asked_at_ms)), "{until_ms} after {asked_at_ms}");
    place.fail(0, Fault::Limited(None));
    assert_eq!(ask().await, HostErrorKind::RateLimited { until_ms: None });
}

pub async fn every_problem_has_its_kind(place: &dyn Place) {
    place.add("me/app", None);
    for (fault, kind) in [
        (Fault::SignedOut, HostErrorKind::NotSignedIn),
        (Fault::NotAllowed, HostErrorKind::NotAllowed),
        (Fault::Broken, HostErrorKind::Unavailable),
        (Fault::Page, HostErrorKind::Unavailable),
    ] {
        place.fail(0, fault);
        let error = place.host().repository("me/app").await.result.unwrap_err();
        assert_eq!(error.kind, kind, "{fault:?}: {}", error.message);
        assert_ne!(error.message, "");
    }
    place.host().repository("me/app").await.result.unwrap();
}

pub async fn an_error_loses_no_change(place: &dyn Place) {
    place.add("me/app", None);
    place.put("me/app", pull("me/app", 1, "a", "c1", place.now_ms()));
    let first = place.host().changes("me/app", None).await.result.unwrap();
    place.pass(Duration::from_mins(1));
    place.put("me/app", pull("me/app", 2, "b", "c1", place.now_ms()));
    for fault in [Fault::Broken, Fault::Limited(None), Fault::Lost, Fault::Page] {
        place.fail(0, fault);
        place.host().changes("me/app", Some(&first.cursor)).await.result.unwrap_err();
    }
    let next = place.host().changes("me/app", Some(&first.cursor)).await.result.unwrap();
    assert!(next.is_complete && next.pulls.iter().any(|pull| pull.number == 2));
}
