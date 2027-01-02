use crate::support::{Player, User, as_agent, command, create, hub, load, run, state, titled, workspace_of};
use huxflux_tasks::{Attention, CheckState, Gate, NewTask, Review, TaskState, passed_gates, review_task};

#[tokio::test]
async fn work_without_gates_waits_for_the_user() {
    let hub = hub();
    let id = create(&hub, titled("x")).await;
    let mut player = Player::on(&hub, id).await;
    player.check(&hub, id, "r1", 0).await;
    let task = load(&hub, id).await.task;
    let check = task.check.unwrap();
    assert_eq!((task.state, task.needs_attention), (TaskState::Checking, Some(Attention::Review)));
    assert_eq!((check.state, check.revision.as_deref()), (CheckState::Review, Some("r1")));

    let worker = as_agent(player.agent);
    assert_eq!(run(&hub, move |tx| review_task(tx, worker, id, &Review::approve())).await, Err("user_only"));
    run(&hub, move |tx| review_task(tx, User, id, &Review::approve())).await.unwrap();
    assert_eq!(state(&hub, id).await, TaskState::Done);
    let workspace = workspace_of(&hub, player.agent).await;
    let gates = hub.read(move |connection| passed_gates(connection, workspace, "r1")).await;
    assert_eq!(gates, ["review"]);
}

#[tokio::test]
async fn the_user_sends_work_back_with_a_comment() {
    let hub = hub();
    let gates = vec![Gate::Review, command("tests")];
    let id = create(&hub, NewTask { gates, ..titled("x") }).await;
    let mut player = Player::on(&hub, id).await;
    assert_eq!(
        run(&hub, move |tx| review_task(tx, User, id, &Review::approve())).await,
        Err("nothing_to_review")
    );
    player.finish(&hub, id).await;
    let early = run(&hub, move |tx| review_task(tx, User, id, &Review::approve())).await;
    assert_eq!(early, Err("nothing_to_review"), "the commands still run");
    run(&hub, move |tx| huxflux_tasks::block_task(tx, User, id, "wait")).await.unwrap();
    run(&hub, move |tx| huxflux_tasks::continue_task(tx, User, id, None)).await.unwrap();
    player.hear().await;

    player.check(&hub, id, "r1", 0).await;
    assert_eq!(
        run(&hub, move |tx| review_task(tx, User, id, &Review::default())).await,
        Err("comment_missing")
    );
    run(&hub, move |tx| review_task(tx, User, id, &Review::reject("Too slow"))).await.unwrap();
    assert_eq!(player.hear().await, "The user looked at your work and wants changes:\n\nToo slow");
    let task = load(&hub, id).await.task;
    assert_eq!((task.state, task.check.unwrap().state), (TaskState::Working, CheckState::Failed));
    let workspace = workspace_of(&hub, player.agent).await;
    let gates = hub.read(move |connection| passed_gates(connection, workspace, "r1")).await;
    assert_eq!(gates, ["tests"], "the review didn't pass");
}
