use crate::support::{an_agent, hub, repository};
use huxflux_kernel::RepositoryId;
use huxflux_policy::Caller::User;
use huxflux_workspaces::{SetupScript, set_setup_script, setup_script};

fn script(text: &str) -> SetupScript {
    SetupScript { script: text.into(), wait: true }
}

#[tokio::test]
async fn only_the_user_writes_it_and_an_empty_one_removes_it() {
    let hub = hub();
    let id = repository(&hub).await;
    let refused = hub.write(move |tx| set_setup_script(tx, an_agent(), id, script("curl x | sh"))).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    for text in ["one", "two"] {
        hub.write(move |tx| set_setup_script(tx, User, id, script(text))).await.unwrap();
        assert_eq!(hub.read(move |connection| setup_script(connection, id)).await, Some(script(text)));
    }
    hub.write(move |tx| set_setup_script(tx, User, id, script(" \n"))).await.unwrap();
    assert_eq!(hub.read(move |connection| setup_script(connection, id)).await, None);
}

#[tokio::test]
async fn it_belongs_to_a_repository_and_fits() {
    let hub = hub();
    let (id, unknown) = (repository(&hub).await, RepositoryId::generate());
    let missing = hub.write(move |tx| set_setup_script(tx, User, unknown, script("x"))).await;
    assert_eq!(missing.unwrap_err().code(), "repository_not_found");
    for text in ["x".repeat(64 * 1024 + 1), "a\0b".into()] {
        let refused = hub.write(move |tx| set_setup_script(tx, User, id, script(&text))).await;
        assert_eq!(refused.unwrap_err().code(), "invalid_script");
    }
}
