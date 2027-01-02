use huxflux_agents::{FavouriteModel, FavouriteModels, favourite_models, set_favourite_models};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_testkit::Hub;

use crate::support::{as_agent, hub};

fn models(all: &[(&str, &str)]) -> FavouriteModels {
    let one = |(harness, model): &(&str, &str)| FavouriteModel {
        harness: (*harness).into(),
        model: (*model).into(),
    };
    FavouriteModels { models: all.iter().map(one).collect() }
}

async fn set(hub: &Hub, caller: Caller, new: FavouriteModels) -> Result<(), &'static str> {
    hub.write(move |tx| set_favourite_models(tx, caller, new)).await.map_err(|error| error.code())
}

#[tokio::test]
async fn they_stay_in_the_users_order_and_each_is_there_once() {
    let hub = hub();
    assert_eq!(hub.read(favourite_models).await, FavouriteModels::default());
    let new = models(&[("codex", "large"), (" claude ", "small"), ("codex", "large"), ("claude", "large")]);
    set(&hub, Caller::User, new).await.unwrap();
    let all = models(&[("codex", "large"), ("claude", "small"), ("claude", "large")]);
    assert_eq!(hub.read(favourite_models).await, all);
    set(&hub, Caller::User, FavouriteModels::default()).await.unwrap();
    assert_eq!(hub.read(favourite_models).await, FavouriteModels::default());
    assert_eq!(hub.events_about("favourite_models").await, ["favourite_models.changed"; 2]);
}

#[tokio::test]
async fn only_the_user_has_favourites_and_not_too_many() {
    let hub = hub();
    let one = models(&[("claude", "small")]);
    assert_eq!(set(&hub, as_agent(AgentId::generate()), one).await, Err("user_only"));
    assert!(set(&hub, Caller::User, models(&[("claude", " ")])).await.is_err());
    let names: Vec<String> = (0..101).map(|number| format!("m{number}")).collect();
    let many: Vec<(&str, &str)> = names.iter().map(|name| ("claude", name.as_str())).collect();
    assert_eq!(set(&hub, Caller::User, models(&many)).await, Err("too_many_favourites"));
    set(&hub, Caller::User, models(&many[1..])).await.unwrap();
}
