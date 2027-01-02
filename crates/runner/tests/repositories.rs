//! What a machine says about a repository before anybody works in it.

use crate::support::{Machine, SOON, git, with_repository};
use huxflux_kernel::Result;
use huxflux_protocol::{LIST_LINES, LineList, ListLines, RepositorySource};
use huxflux_workspaces::check_folder_there;
use tokio::fs;

#[tokio::test]
async fn only_a_folder_that_is_there_can_be_used() {
    let (mut machine, folder, _) = with_repository().await;
    let check = async |machine: &Machine, folder: String| {
        check_folder_there(&machine.hub.live, machine.id, &folder).await
    };
    let path = folder.to_string_lossy().into_owned();
    assert_eq!(check(&machine, path.clone()).await.unwrap(), None);
    for missing in ["/gone", "/a.txt"] {
        let refused = check(&machine, format!("{path}{missing}")).await.unwrap_err();
        assert_eq!(refused.code(), "folder_missing", "{refused}");
    }
    assert_eq!(check(&machine, "app".into()).await.unwrap_err().code(), "invalid_folder");
    machine.cut().await;
    let unknown = check(&machine, format!("{path}/gone")).await.unwrap();
    assert!(unknown.unwrap().contains("isn't connected"));
}

#[tokio::test]
async fn lines_come_from_the_copy_or_from_where_the_repository_is() {
    let (machine, folder, id) = with_repository().await;
    git(&folder, &["branch", "fix/login"]).await;
    let path = folder.to_string_lossy().into_owned();
    let list = async |url: Option<&str>, folder: Option<&str>, fetch| -> Result<Vec<String>> {
        let (url, folder) = (url.map(Into::into), folder.map(Into::into));
        let repository = RepositorySource { id, url, folder, without_fetch: false };
        let content = ListLines { repository, fetch, text: String::new(), limit: 9 };
        let found = machine.hub.live.ask::<LineList>(machine.id, LIST_LINES, &content, SOON).await?;
        Ok(found.lines.into_iter().map(|line| line.name).collect())
    };
    assert_eq!(list(None, Some(&path), false).await.unwrap(), ["main", "fix/login"]);
    assert_eq!(list(Some(&path), None, false).await.unwrap(), ["main", "fix/login"], "without a copy");
    assert_eq!(list(None, None, false).await.unwrap_err().code(), "no_copy_on_machine");

    let copy = machine.setup.home.join("repositories").join(id.to_string());
    fs::create_dir_all(copy.parent().unwrap()).await.unwrap();
    git(&folder, &["clone", "--quiet", "--no-checkout", ".", copy.to_str().unwrap()]).await;
    git(&folder, &["branch", "later"]).await;
    assert_eq!(list(Some(&path), None, false).await.unwrap(), ["main", "fix/login"]);
    assert_eq!(list(Some(&path), None, true).await.unwrap(), ["main", "fix/login", "later"]);
}
