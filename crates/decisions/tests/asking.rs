use huxflux_decisions::{ask, disconnect_decider};
use huxflux_policy::Caller::User;

use crate::support::{KEY, hub, played, question};

#[tokio::test]
async fn without_a_connection_nobody_is_asked() {
    let hub = hub();
    assert_eq!(ask(&hub.store, &hub.deciders, question()).await.unwrap(), None);
    assert!(hub.played.heard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn it_can_always_say_that_none_fits_and_gets_a_text_of_limited_length() {
    let hub = hub();
    hub.connect(User, played(Some(KEY))).await.unwrap();
    hub.played.says(&[("web", 0.95), ("api", 0.03), ("unsure", 0.02)]);
    let long = huxflux_decisions::Question { text: "å".repeat(20_000), ..question() };
    let verdict = ask(&hub.store, &hub.deciders, long).await.unwrap().unwrap();
    assert_eq!(verdict.chosen.as_deref(), Some("web"));
    let heard = hub.played.heard.lock().unwrap();
    let (access, asked) = &heard[0];
    assert_eq!(access.key.as_ref().map(huxflux_kernel::ApiKey::reveal), Some(KEY));
    assert_eq!(asked.text.chars().count(), 8000);
    assert_eq!(
        asked.options.iter().map(|one| one.name.as_str()).collect::<Vec<_>>(),
        ["web", "api", "unsure"]
    );
}

#[tokio::test]
async fn a_problem_is_shown_until_it_works_again_and_told_once() {
    let hub = hub();
    hub.connect(User, played(Some(KEY))).await.unwrap();
    let problem = async || {
        let verdict = ask(&hub.store, &hub.deciders, question()).await.unwrap();
        (verdict.is_some(), hub.connection().await.unwrap().problem)
    };
    hub.played.fails("It is off.");
    assert_eq!(problem().await, (false, Some("It is off.".into())));
    assert_eq!(problem().await, (false, Some("It is off.".into())));
    assert_eq!(hub.events().await.len(), 2, "once for the connection and once for the problem");
    hub.played.says(&[("web", 1.0)]);
    assert_eq!(problem().await, (false, Some("Its answer doesn't fit the question.".into())));
    hub.played.says(&[("web", 0.5), ("api", 0.5), ("unsure", 0.0)]);
    assert_eq!(problem().await, (true, None));
}

/// The clock of the test runs only while everything waits, so this takes no time.
#[tokio::test]
async fn one_that_never_answers_is_given_up() {
    let hub = hub();
    hub.connect(User, played(Some(KEY))).await.unwrap();
    let asking = ask(&hub.store, &hub.deciders, question());
    let ticking = async {
        while hub.played.heard.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        tokio::time::pause();
        tokio::time::advance(std::time::Duration::from_secs(9)).await;
        tokio::time::resume();
    };
    let (verdict, ()) = tokio::join!(asking, ticking);
    assert_eq!(verdict.unwrap(), None);
    assert_eq!(hub.connection().await.unwrap().problem.as_deref(), Some("It took too long to answer."));
}

#[tokio::test]
async fn a_late_problem_does_not_bring_back_a_removed_key() {
    let hub = hub();
    hub.connect(User, played(Some(KEY))).await.unwrap();
    let asking = ask(&hub.store, &hub.deciders, question());
    let removing = async {
        while hub.played.heard.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        hub.store.write(|tx| disconnect_decider(tx, User)).await.unwrap();
        tokio::time::pause();
        tokio::time::advance(std::time::Duration::from_secs(9)).await;
        tokio::time::resume();
    };
    let (verdict, ()) = tokio::join!(asking, removing);
    assert_eq!(verdict.unwrap(), None);
    assert_eq!(hub.connection().await, None);
}
