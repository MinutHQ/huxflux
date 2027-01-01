use huxflux_policy::{Action, Answer, Caller, Level, Scope, set_level, waiting_requests};
use huxflux_profiles::Access;
use huxflux_protocol::{AccessLevel, Browser, RunsIn};
use huxflux_sites::use_site;

use crate::support::{CHROME, World};

const SITE: &str = "https://example.com";
const OTHER: &str = "https://mail.example.com";

#[tokio::test]
async fn the_user_allows_each_site_once_for_each_agent() {
    let world = World::new().await;
    let (agent, colleague) = (world.with_chrome().await, world.with_chrome().await);
    assert_eq!(world.uses(agent, None).await, Ok(vec![]));
    assert_eq!(world.uses(agent, Some(SITE)).await, Err("waiting".into()));
    assert_eq!(world.uses(agent, Some(SITE)).await, Err("waiting".into()));
    let [request] = world.hub.read(waiting_requests).await.try_into().unwrap();
    assert!(
        request.summary.contains(SITE) && request.summary.contains("in your name"),
        "{}",
        request.summary
    );
    assert_eq!(world.uses(agent, None).await, Ok(vec![]), "asking gives nothing");

    world.answer(Answer::Approve).await;
    assert_eq!(world.uses(agent, Some(SITE)).await, Ok(vec![SITE.into()]));
    assert_eq!(world.uses(agent, Some(SITE)).await, Ok(vec![SITE.into()]), "asked once");
    assert_eq!(world.uses(agent, None).await, Ok(vec![SITE.into()]));
    assert_eq!(world.uses(colleague, None).await, Ok(vec![]));
    assert_eq!(
        world.uses(agent, Some(OTHER)).await,
        Err("waiting".into()),
        "a part of a site is another one"
    );
}

#[tokio::test]
async fn a_no_gives_nothing() {
    let world = World::new().await;
    let agent = world.with_chrome().await;
    assert_eq!(world.uses(agent, Some(SITE)).await, Err("waiting".into()));
    world.answer(Answer::Decline).await;
    assert_eq!(world.uses(agent, Some(SITE)).await, Err("Declined".into()));
    assert_eq!(world.uses(agent, None).await, Ok(vec![]));
}

#[tokio::test]
async fn nobody_gets_anything_whom_the_user_did_not_give_their_chrome() {
    let world = World::new().await;
    let agent = world.agent().await;
    let refused = Err("chrome_not_given".to_owned());
    assert_eq!(world.uses(agent, Some(SITE)).await, refused);
    world.give(agent, CHROME).await;
    world.allow(agent, SITE).await;
    for other in [
        Access { browser: Browser::None, ..CHROME },
        Access { browser: Browser::Own, ..CHROME },
        Access { browser: Browser::Own, level: AccessLevel::Full, ..CHROME },
        Access { browser: Browser::Own, runs_in: RunsIn::LocalSandbox, ..CHROME },
    ] {
        world.give(agent, other).await;
        assert_eq!(world.uses(agent, None).await, refused, "{other:?}");
    }
    let error = world.hub.write(|tx| use_site(tx, Caller::User, None)).await.unwrap_err();
    assert_eq!(error.code(), "agent_only");
}

#[tokio::test]
async fn nothing_but_a_site_on_the_internet_reaches_the_user() {
    let world = World::new().await;
    let agent = world.with_chrome().await;
    for other in ["http://localhost:3000", "http://10.0.0.1", "chrome://settings", "https://example.com/a"] {
        assert_eq!(world.uses(agent, Some(other)).await, Err("site_refused".into()), "{other}");
    }
    assert_eq!(world.hub.read(waiting_requests).await, []);
}

#[tokio::test]
async fn turned_off_it_stops_at_once_also_for_sites_from_before() {
    let world = World::new().await;
    let agent = world.with_chrome().await;
    world.allow(agent, SITE).await;
    let off = |tx: &mut huxflux_store::Tx<'_>| {
        set_level(tx, Caller::User, Scope::Default, Action::UseSite, Some(Level::Never))
    };
    world.hub.write(off).await.unwrap();
    assert_eq!(world.uses(agent, None).await, Err("Denied".into()));
}
