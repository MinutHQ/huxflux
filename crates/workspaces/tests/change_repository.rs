use crate::support::{URL, an_agent, create, hub, on_line, repository};
use huxflux_kernel::{ProjectId, RepositoryId};
use huxflux_policy::Caller::User;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace};
use huxflux_workspaces::{
    NewWorkspace, Repository, RepositoryFolder, change_repository, repositories, set_repository_folder,
};

#[tokio::test]
async fn the_user_changes_its_name_and_base_and_reads_them_back_with_its_folders() {
    let hub = hub();
    let (machine, id) = (hub.pair().await, repository(&hub).await);
    hub.write(move |tx| set_repository_folder(tx, User, id, machine, "/home/me/app")).await.unwrap();
    hub.write(move |tx| change_repository(tx, User, id, " shop ", Some("upstream/main"))).await.unwrap();
    let known = Repository {
        id,
        name: "shop".into(),
        url: Some(URL.into()),
        base: Some("upstream/main".into()),
        folders: vec![RepositoryFolder { machine, folder: "/home/me/app".into() }],
    };
    assert_eq!(hub.read(repositories).await, std::slice::from_ref(&known));

    hub.write(move |tx| change_repository(tx, User, id, "shop", None)).await.unwrap();
    assert_eq!(hub.read(repositories).await, [Repository { base: None, ..known }]);
}

#[tokio::test]
async fn what_makes_no_sense_is_refused() {
    let hub = hub();
    let id = repository(&hub).await;
    let change = async |caller, id, name: &'static str, base: Option<&'static str>| {
        hub.write(move |tx| change_repository(tx, caller, id, name, base)).await.unwrap_err().code()
    };
    assert_eq!(change(an_agent(), id, "app", None).await, "user_only");
    assert_eq!(change(User, RepositoryId::generate(), "app", None).await, "repository_not_found");
    assert_eq!(change(User, id, " ", None).await, "invalid_name");
    for base in ["", "--upload-pack=x", "a\nb"] {
        assert_eq!(change(User, id, "app", Some(base)).await, "invalid_line", "{base:?}");
    }
}

#[tokio::test]
async fn new_work_starts_from_the_base_unless_something_else_is_asked_for() {
    let hub = hub();
    let (machine, id) = (hub.pair().await, repository(&hub).await);
    let mut runner = hub.connect(machine).await;
    hub.write(move |tx| set_repository_folder(tx, User, id, machine, "/home/me/app")).await.unwrap();
    hub.write(move |tx| change_repository(tx, User, id, "app", Some("develop"))).await.unwrap();
    let plain = |line| NewWorkspace { base: None, ..on_line(id, line) };
    let cases = [
        (plain("a"), Some("develop")),
        (NewWorkspace { project: Some(ProjectId::generate()), ..plain("b") }, Some("develop")),
        (on_line(id, "c"), Some("main")),
        (NewWorkspace { direct: true, line: None, ..plain("") }, None),
    ];
    for (new, expected) in cases {
        create(&hub, machine, new).await.unwrap();
        let (_, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        assert_eq!(prepare.base.as_deref(), expected);
    }
}
