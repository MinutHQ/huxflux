use huxflux_kernel::{RepositoryId, TaskId};
use huxflux_tasks::{
    Assignee, Attention, NewTask, NewWorker, RepositoryChoice, RepositoryOption, TaskChange, Undecided,
    change_task, confirmed_repositories, settle_repository, undecided, undo_change,
};
use huxflux_testkit::Hub;

use crate::support::{Player, User, create, give, hub, load, new_worker, repository, run, titled};

fn placeless(title: &str) -> NewTask {
    NewTask { choose_repository: true, ..titled(title) }
}

async fn waiting(hub: &Hub) -> Vec<Undecided> {
    hub.read(undecided).await
}

async fn settle(hub: &Hub, asked: Undecided, repository: Option<RepositoryId>, choice: RepositoryChoice) {
    run(hub, move |tx| settle_repository(tx, &asked, repository, Some(choice))).await.unwrap();
}

fn guess(repository: RepositoryId) -> RepositoryChoice {
    let options = vec![RepositoryOption { repository, percent: Some(95) }];
    RepositoryChoice::Likely { because: "It fits".into(), options }
}

async fn in_repository(hub: &Hub, id: TaskId) -> (Option<RepositoryId>, Option<RepositoryChoice>) {
    let task = load(hub, id).await.task;
    (task.repository, task.repository_choice)
}

fn naming(to: Assignee, repository: RepositoryId) -> Assignee {
    let Assignee::New(new) = to else { panic!() };
    Assignee::New(NewWorker { repository: Some(repository), ..new })
}

#[tokio::test]
async fn nobody_starts_in_a_guess_that_was_not_named() {
    let hub = hub();
    let (web, api, machine) = (repository(&hub).await, repository(&hub).await, hub.pair().await);
    let first = create(&hub, placeless("a")).await;
    assert_eq!(give(&hub, User, first, new_worker(machine)).await, Err("choosing_repository"));
    settle(&hub, waiting(&hub).await.remove(0), Some(web), guess(web)).await;
    assert_eq!(waiting(&hub).await, []);
    assert_eq!(give(&hub, User, first, new_worker(machine)).await, Err("repository_not_confirmed"));
    give(&hub, User, first, naming(new_worker(machine), web)).await.unwrap();
    assert_eq!(in_repository(&hub, first).await, (Some(web), Some(RepositoryChoice::ByUser)));

    let second = create(&hub, placeless("b")).await;
    settle(&hub, waiting(&hub).await.remove(0), Some(web), guess(web)).await;
    give(&hub, User, second, naming(new_worker(machine), api)).await.unwrap();
    assert_eq!(in_repository(&hub, second).await.0, Some(api), "corrected on the way");
    let confirmed = hub.read(confirmed_repositories).await;
    let confirmed: Vec<_> = confirmed.iter().map(|one| (one.title.as_str(), one.repository)).collect();
    assert_eq!(confirmed, [("b", api), ("a", web)]);
}

#[tokio::test]
async fn a_fact_needs_no_confirmation_and_is_not_learned() {
    let hub = hub();
    let (web, machine) = (repository(&hub).await, hub.pair().await);
    let id = create(&hub, placeless("a")).await;
    let known = RepositoryChoice::Known { because: "It has its address".into() };
    settle(&hub, waiting(&hub).await.remove(0), Some(web), known.clone()).await;
    give(&hub, User, id, new_worker(machine)).await.unwrap();
    assert_eq!(in_repository(&hub, id).await, (Some(web), Some(known)));
    assert_eq!(hub.read(confirmed_repositories).await, []);
}

#[tokio::test]
async fn without_an_answer_the_user_is_asked() {
    let hub = hub();
    let (web, machine) = (repository(&hub).await, hub.pair().await);
    let id = create(&hub, placeless("a")).await;
    settle(&hub, waiting(&hub).await.remove(0), None, RepositoryChoice::Ask { options: vec![] }).await;
    assert_eq!(load(&hub, id).await.task.needs_attention, Some(Attention::Repository));
    assert_eq!(give(&hub, User, id, new_worker(machine)).await, Err("repository_needed"));
    let place = TaskChange { repository: Some(web), ..TaskChange::default() };
    run(&hub, move |tx| change_task(tx, User, id, place)).await.unwrap();
    assert_eq!(load(&hub, id).await.task.needs_attention, None);
    give(&hub, User, id, new_worker(machine)).await.unwrap();
}

#[tokio::test]
async fn an_answer_about_the_old_text_does_not_count() {
    let hub = hub();
    let web = repository(&hub).await;
    let id = create(&hub, placeless("old")).await;
    let old = waiting(&hub).await.remove(0);
    let renamed = TaskChange { title: Some("new".into()), ..TaskChange::default() };
    run(&hub, move |tx| change_task(tx, User, id, renamed)).await.unwrap();
    settle(&hub, old, Some(web), guess(web)).await;
    assert_eq!(in_repository(&hub, id).await, (None, Some(RepositoryChoice::Waiting)));

    settle(&hub, waiting(&hub).await.remove(0), Some(web), guess(web)).await;
    let changes = load(&hub, id).await.changes;
    let [_, edit, settled] = changes.as_slice() else { panic!("{changes:?}") };
    assert!(edit.can_undo && !settled.can_undo, "the hub would only choose again");
    let edit = edit.id;
    run(&hub, move |tx| undo_change(tx, User, edit)).await.unwrap();
    assert_eq!(waiting(&hub).await[0].title, "old", "it looks again for the text that is back");
}

#[tokio::test]
async fn what_the_user_chose_stays_whatever_the_text_says() {
    let hub = hub();
    let web = repository(&hub).await;
    let id = create(&hub, NewTask { repository: Some(web), ..placeless("a") }).await;
    let renamed = TaskChange { title: Some("new".into()), ..TaskChange::default() };
    run(&hub, move |tx| change_task(tx, User, id, renamed)).await.unwrap();
    assert_eq!(in_repository(&hub, id).await, (Some(web), Some(RepositoryChoice::ByUser)));
}

#[tokio::test]
async fn an_existing_worker_brings_its_repository() {
    let hub = hub();
    let web = repository(&hub).await;
    let first = create(&hub, NewTask { repository: Some(web), ..titled("a") }).await;
    let player = Player::on(&hub, first).await;
    run(&hub, move |tx| huxflux_tasks::close_task(tx, User, first)).await.unwrap();
    let second = create(&hub, placeless("b")).await;
    give(&hub, User, second, Assignee::Agent { agent: player.agent }).await.unwrap();
    assert_eq!(in_repository(&hub, second).await, (Some(web), Some(RepositoryChoice::ByUser)));
}
