//! From a push to the agent hearing about it, while GitHub misbehaves.

use std::time::Duration;

use serde_json::json;

use crate::support::{
    pull::{check, open, said, with},
    server::Fault,
    world::{MINUTE, World},
};

const LIMITED: Fault =
    Fault::Status(403, &[("retry-after", "120")], "You have exceeded a secondary rate limit.");
const BROKEN: Fault = Fault::Status(502, &[], "Bad gateway");

/// Plays many mixes of faults. A failure prints the seed.
#[tokio::test]
async fn news_arrives_once_whatever_goes_wrong() {
    for seed in 0..12 {
        fastrand::seed(seed);
        let mut world = World::new().await;
        let worker = world.worker().await;
        let faults = [Fault::OldAnswer, LIMITED, BROKEN, Fault::LimitInBody, Fault::OldAnswer];
        let mix = |world: &World| {
            let some: Vec<_> = (0..4).map(|_| faults[fastrand::usize(..faults.len())].clone()).collect();
            world.server.fail(&some);
        };
        world.publish(worker, "me/app", "a", "1").await;
        let mut pull = open(1, "a", "1");
        pull.checks = vec![check("test", "")];
        world.server.open("me/app", pull);
        mix(&world);
        world.pass(10 * MINUTE).await;
        world.server.change("me/app", 1, |pull| pull.checks = vec![check("test", "FAILURE")]);
        mix(&world);
        world.pass(20 * MINUTE).await;
        let at = "2026-01-05T08:30:00Z".parse().unwrap();
        let review = json!({ "state": "CHANGES_REQUESTED", "submittedAt": "2026-01-05T08:30:00Z" });
        world.server.update("me/app", 1, |pull| {
            pull.reviews.push(with(said("r1", "ann", "MEMBER", at), &review));
            pull.comments.push(said("c1", "stranger", "NONE", at));
        });
        mix(&world);
        // Each limit can last until the end of an hour.
        world.pass(Duration::from_hours(12)).await;

        assert_eq!(world.numbers(worker).await, [1], "seed {seed}");
        let told = world.told().await;
        let all: String = told.iter().map(|(_, text)| text.as_str()).collect();
        let count = |text: &str| all.matches(text).count();
        let counts = (count("\"CI / test\" failed"), count("ann requested changes"), count("stranger"));
        assert_eq!(counts, (1, 1, 0), "seed {seed}: {told:#?}");
    }
}
