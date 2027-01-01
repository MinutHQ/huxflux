use huxflux_kernel::{ProfileId, ProjectId};
use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{Access, access_in, access_of, limits_of, set_access};
use huxflux_protocol::{AccessLevel, Browser, Limits, Network, RunsIn};

use crate::support::{FULL, content, hub, restricted, someone};

#[tokio::test]
async fn without_a_choice_agents_are_restricted() {
    let (hub, agent) = (hub(), someone(None));
    let limits = hub.read(move |connection| limits_of(connection, agent)).await;
    assert_eq!((limits.runs_in, limits.level), (RunsIn::Machine, AccessLevel::Limited));
    assert_eq!(limits.change, [] as [String; 0]);
    assert!(matches!(limits.network, Network::Hosts(hosts) if !hosts.is_empty()));
}

#[tokio::test]
async fn the_closest_choice_counts() {
    let project = ProjectId::generate();
    let (hub, agent) = (hub(), someone(Some(project)));
    let id = hub.profile(content("Docs", &[], Network::Nothing)).await;
    let steps = [
        (Scope::Default, FULL),
        (Scope::Project(project), restricted(None)),
        (Scope::Agent(agent.agent), restricted(Some(id))),
    ];
    for (scope, access) in steps {
        hub.set(scope, access).await;
        assert_eq!(hub.read(move |connection| access_of(connection, agent)).await, access);
    }
    hub.write(move |tx| set_access(tx, Caller::User, Scope::Agent(agent.agent), None)).await.unwrap();
    let info =
        hub.read(move |connection| access_in(connection, Scope::Agent(agent.agent), Some(agent))).await;
    assert_eq!((info.chosen, info.applies), (None, restricted(None)));

    let other = someone(None);
    assert_eq!(hub.read(move |connection| limits_of(connection, other)).await, Limits::full(RunsIn::Machine));
}

#[tokio::test]
async fn an_agent_can_not_choose_and_a_profile_must_exist() {
    let (hub, agent) = (hub(), someone(None));
    let scope = Scope::Agent(agent.agent);
    for access in [Some(FULL), Some(restricted(None)), None] {
        let error =
            hub.write(move |tx| set_access(tx, Caller::Agent(agent), scope, access)).await.unwrap_err();
        assert_eq!(error.code(), "user_only");
    }
    let missing = Some(restricted(Some(ProfileId::generate())));
    let error = hub.write(move |tx| set_access(tx, Caller::User, scope, missing)).await.unwrap_err();
    assert_eq!(error.code(), "profile_not_found");
}

#[tokio::test]
async fn a_browser_is_off_until_the_user_turns_it_on() {
    let (hub, agent) = (hub(), someone(None));
    let browser = async || hub.read(move |connection| limits_of(connection, agent)).await.browser;
    assert_eq!(browser().await, Browser::None);
    for access in [restricted(None), FULL] {
        for chosen in [Browser::None, Browser::Own] {
            hub.set(Scope::Default, Access { browser: chosen, ..access }).await;
            assert_eq!(browser().await, chosen);
        }
    }
    // A choice that says nothing about it turns it off again.
    let access: Access = serde_json::from_str(r#"{ "runs_in": "machine", "level": "full" }"#).unwrap();
    hub.set(Scope::Agent(agent.agent), access).await;
    assert_eq!(browser().await, Browser::None);
}

#[tokio::test]
async fn the_users_chrome_is_for_one_worker_and_only_the_user_gives_it() {
    let (hub, agent) = (hub(), someone(None));
    let chrome = Access { browser: Browser::Chrome, ..restricted(None) };
    let set = async |caller, scope, access| {
        let done = hub.write(move |tx| set_access(tx, caller, scope, Some(access))).await;
        done.map_err(|error| error.code().to_owned())
    };
    let scope = Scope::Agent(agent.agent);
    assert_eq!(set(Caller::User, Scope::Default, chrome).await, Err("chrome_refused".into()));
    assert_eq!(
        set(Caller::User, scope, Access { browser: Browser::Chrome, ..FULL }).await,
        Err("chrome_refused".into())
    );
    assert_eq!(set(Caller::Agent(agent), scope, chrome).await, Err("user_only".into()));
    assert_eq!(set(Caller::User, scope, chrome).await, Ok(()));
    assert_eq!(hub.read(move |connection| limits_of(connection, agent)).await.browser, Browser::Chrome);
}
