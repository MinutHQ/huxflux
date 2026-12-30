use huxflux_kernel::TaskId;
use huxflux_tasks::{Attention, IssueNews, Progress, TaskIssue, follow_issue, go_on_with_task};
use huxflux_testkit::Hub;

use crate::support::{Player, User, as_agent, create, hub, load, run, titled};

async fn over(hub: &Hub, id: TaskId, progress: Progress) {
    let issue = TaskIssue { progress: Some(progress), is_linked: true, ..TaskIssue::default() };
    let news = IssueNews { issue, moved_to: Some(progress), ..IssueNews::default() };
    run(hub, move |tx| follow_issue(tx, id, news)).await.unwrap();
}

#[tokio::test]
async fn only_the_user_decides_and_only_while_the_issue_is_over() {
    let hub = hub();
    let id = create(&hub, titled("a")).await;
    let player = Player::on(&hub, id).await;
    let go_on = async |caller| run(&hub, move |tx| go_on_with_task(tx, caller, id)).await;
    assert_eq!(go_on(User).await, Err("issue_not_over"));
    over(&hub, id, Progress::Closed).await;
    assert_eq!(load(&hub, id).await.task.needs_attention, Some(Attention::IssueOver));
    assert_eq!(go_on(as_agent(player.agent)).await, Err("user_only"));
    go_on(User).await.unwrap();
    // What else there is to say about its worker.
    assert_eq!(load(&hub, id).await.task.needs_attention, Some(Attention::WorkerStopped));
    assert_eq!(go_on(User).await, Err("issue_not_over"));
}
