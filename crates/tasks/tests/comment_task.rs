use crate::support::{Player, User, as_agent, create, hub, load, run, titled};
use huxflux_tasks::comment_task;

#[tokio::test]
async fn the_user_and_the_worker_write_comments_that_wake_nobody() {
    let hub = hub();
    let (id, other) = (create(&hub, titled("x")).await, create(&hub, titled("y")).await);
    let mut player = Player::on(&hub, id).await;
    let worker = as_agent(player.agent);
    run(&hub, move |tx| comment_task(tx, User, id, " one ")).await.unwrap();
    run(&hub, move |tx| comment_task(tx, worker, id, "two")).await.unwrap();
    let comments = load(&hub, id).await.comments;
    let written: Vec<_> = comments.iter().map(|one| (one.author.as_str(), one.text.as_str())).collect();
    assert_eq!(written, [("user", "one"), (player.agent.to_string().as_str(), "two")]);
    assert!(player.is_left_alone().await);
    assert_eq!(
        run(&hub, move |tx| comment_task(tx, worker, other, "x")).await.map(drop),
        Err("task_not_found")
    );
    assert_eq!(run(&hub, move |tx| comment_task(tx, User, id, " ")).await.map(drop), Err("invalid_text"));
}
