#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::RepositoryId;
use huxflux_policy::Caller;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace};
use huxflux_workspaces::{add_repository, set_repository_folder};
use support::{create, hub, on_line};

#[tokio::test]
async fn a_repository_without_an_address_needs_a_folder_on_the_machine() {
    let hub = hub();
    let machine = hub.pair().await;
    let id = hub.write(|tx| add_repository(tx, Caller::User, "notes", None)).await.unwrap();
    let missing = create(&hub, machine, on_line(id, "a")).await;
    assert_eq!(missing.unwrap_err().code(), "repository_not_on_machine");

    for folder in ["/old", "/home/me/notes"] {
        hub.write(move |tx| set_repository_folder(tx, Caller::User, id, machine, folder)).await.unwrap();
    }
    create(&hub, machine, on_line(id, "a")).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (_, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(prepare.repository.unwrap().folder.as_deref(), Some("/home/me/notes"));
}

#[tokio::test]
async fn the_repository_must_exist() {
    let hub = hub();
    let (machine, id) = (hub.pair().await, RepositoryId::generate());
    let unknown = hub.write(move |tx| set_repository_folder(tx, Caller::User, id, machine, "/a")).await;
    assert_eq!(unknown.unwrap_err().code(), "repository_not_found");
}
