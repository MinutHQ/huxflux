use crate::support::{an_agent, create, hub, on_line, repository};
use huxflux_policy::Caller::User;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, UpdateWith};
use huxflux_workspaces::{SourceControl, set_repository_folder, set_source_control, source_control};

#[tokio::test]
async fn only_the_user_changes_it_and_every_change_is_told_once() {
    let hub = hub();
    let default = SourceControl { fetch_first: true, update_with: UpdateWith::Merge };
    assert_eq!(hub.read(source_control).await, default);
    let new = SourceControl { fetch_first: false, update_with: UpdateWith::Rebase };
    let by_agent = new.clone();
    let refused = hub.write(move |tx| set_source_control(tx, an_agent(), by_agent)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    for _ in 0..2 {
        let new = new.clone();
        hub.write(move |tx| set_source_control(tx, User, new)).await.unwrap();
    }
    assert_eq!(hub.read(source_control).await, new);
    assert_eq!(hub.events_about("source-control").await, ["source_control.changed"]);
}

#[tokio::test]
async fn new_work_is_fetched_first_unless_the_user_turned_it_off() {
    let hub = hub();
    let (machine, id) = (hub.pair().await, repository(&hub).await);
    let mut runner = hub.connect(machine).await;
    hub.write(move |tx| set_repository_folder(tx, User, id, machine, "/home/me/app")).await.unwrap();
    for (fetch_first, line) in [(true, "a"), (false, "b")] {
        let new = SourceControl { fetch_first, ..SourceControl::default() };
        hub.write(move |tx| set_source_control(tx, User, new)).await.unwrap();
        create(&hub, machine, on_line(id, line)).await.unwrap();
        let (_, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        assert_eq!(prepare.repository.unwrap().without_fetch, !fetch_first);
    }
}

#[test]
fn what_an_app_leaves_out_has_its_default() {
    let read: SourceControl = serde_json::from_str(r#"{ "fetch_first": false }"#).unwrap();
    assert_eq!(read, SourceControl { fetch_first: false, ..SourceControl::default() });
}
