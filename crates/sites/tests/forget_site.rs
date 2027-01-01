use huxflux_policy::Caller;
use huxflux_sites::{allowed_sites, forget_site};

use crate::support::{World, as_agent};

const SITE: &str = "https://example.com";

#[tokio::test]
async fn a_site_that_was_taken_back_is_asked_for_again() {
    let world = World::new().await;
    let agent = world.with_chrome().await;
    world.allow(agent, SITE).await;
    let forget = async |caller| {
        let done = world.hub.write(move |tx| forget_site(tx, caller, agent, SITE)).await;
        done.map_err(|error| error.code().to_owned())
    };
    let sites = async || world.hub.read(move |connection| allowed_sites(connection, agent)).await;
    assert_eq!(forget(as_agent(agent)).await, Err("user_only".into()));
    let [site] = sites().await.try_into().unwrap();
    assert_eq!((site.site.as_str(), site.machine), (SITE, world.machine));

    assert_eq!(forget(Caller::User).await, Ok(()));
    assert_eq!(forget(Caller::User).await, Err("site_not_found".into()));
    assert_eq!(sites().await, []);
    assert_eq!(world.uses(agent, None).await, Ok(vec![]));
    assert_eq!(world.uses(agent, Some(SITE)).await, Err("waiting".into()), "the old answer is used up");
    let kinds = world.hub.events_about(&format!("agent:{agent}")).await;
    let about_sites: Vec<_> = kinds.iter().filter(|kind| kind.starts_with("site.")).collect();
    assert_eq!(about_sites, ["site.allowed", "site.forgotten"]);
}
