use crate::support::{an_agent, create, hub, on_line, repository};
use huxflux_kernel::RepositoryId;
use huxflux_policy::Caller::User;
use huxflux_workspaces::{NewWorkspace, run_script, run_script_in, set_run_script};

#[tokio::test]
async fn only_the_user_writes_it_and_an_empty_one_removes_it() {
    let hub = hub();
    let (machine, id) = (hub.pair().await, repository(&hub).await);
    let refused = hub.write(move |tx| set_run_script(tx, an_agent(), id, "curl x | sh")).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let workspace = create(&hub, machine, on_line(id, "a")).await.unwrap();
    let empty = create(&hub, machine, NewWorkspace::default()).await.unwrap();
    for (written, expected) in
        [("npm start", Some("npm start")), ("make run", Some("make run")), (" \n", None)]
    {
        hub.write(move |tx| set_run_script(tx, User, id, written)).await.unwrap();
        assert_eq!(hub.read(move |connection| run_script(connection, id)).await.as_deref(), expected);
        let here = hub.read(move |connection| run_script_in(connection, workspace)).await;
        assert_eq!(here.as_deref(), expected);
    }
    assert_eq!(hub.read(move |connection| run_script_in(connection, empty)).await, None);
}

#[tokio::test]
async fn it_belongs_to_a_repository_and_fits() {
    let hub = hub();
    let (id, unknown) = (repository(&hub).await, RepositoryId::generate());
    let missing = hub.write(move |tx| set_run_script(tx, User, unknown, "x")).await;
    assert_eq!(missing.unwrap_err().code(), "repository_not_found");
    let refused = hub.write(move |tx| set_run_script(tx, User, id, &"x".repeat(64 * 1024 + 1))).await;
    assert_eq!(refused.unwrap_err().code(), "invalid_script");
}
