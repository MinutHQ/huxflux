//! Files that are named in messages, and how an app finds them.

use std::path::Path;

use crate::support::{Machine, SOON, add, git, repository, wait_while, with_repository};
use huxflux_agents::{Activity, AsCommand, Delivery, NewAgent, NewMessage, send_message, tell_agent};
use huxflux_kernel::{AgentId, RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{
    FIND_FILES, FIND_IN_REPOSITORY, FindFiles, FindInRepository, FoundFiles, RepositorySource, Search,
};
use huxflux_workspaces::WorkspaceState;
use tokio::fs;

async fn worker(quirks: &str) -> (Machine, AgentId, std::path::PathBuf) {
    let machine = Machine::start(quirks, |_| {}).await;
    let folder = repository(machine.files.path().join("app")).await;
    let repository = add(&machine, &folder).await;
    let new = NewAgent { repository: Some(repository), ..machine.new_agent() };
    let agent = machine.try_create(new).await;
    let folder = wait_while(&machine, agent, WorkspaceState::Preparing).await.folder.unwrap();
    fs::write(Path::new(&folder).join("b c.txt"), "x").await.unwrap();
    (machine, agent, folder.into())
}

#[tokio::test]
async fn the_agent_gets_paths_that_are_right_where_it_works() {
    let (machine, agent, _) = worker("commands").await;
    let typed = "say @a.txt @\"b c.txt\" @gone.txt @/etc/passwd";
    let read = "`a.txt` `b c.txt` @gone.txt @ /etc/passwd";
    machine.say(agent, typed).await;
    assert_eq!(machine.outcome(agent).await.0, "finished");
    assert_eq!(machine.texts(agent).await, [typed, read], "the chat shows what the user typed");

    machine.say(agent, "wait").await;
    machine.until_activity(agent, Activity::Working).await;
    machine.send(agent, "@a.txt", Delivery::ThisTurn).await;
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.pop().unwrap(), "heard `a.txt`");

    let new = NewMessage {
        text: "/review @a.txt @\"b c.txt\"".into(),
        command: AsCommand::Always,
        ..NewMessage::default()
    };
    machine.hub.write(move |tx| send_message(tx, Caller::User, agent, new)).await.unwrap();
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.pop().unwrap(), "ran /review a.txt \"b c.txt\"");

    let news = "say @a.txt @/etc/passwd".to_owned();
    machine.hub.write(move |tx| tell_agent(tx, agent, "news".into(), news)).await.unwrap();
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.pop().unwrap(), "`a.txt` @ /etc/passwd", "not from the user");
}

#[tokio::test]
async fn a_file_that_is_gone_when_its_message_is_sent_is_only_text() {
    let (machine, agent, folder) = worker("").await;
    machine.say(agent, "wait").await;
    machine.until_activity(agent, Activity::Working).await;
    machine.say(agent, "say @a.txt").await;
    fs::remove_file(folder.join("a.txt")).await.unwrap();
    machine.send(agent, "go", Delivery::ThisTurn).await;
    machine.until_texts(agent, &["wait", "go", "heard go", "say @a.txt", "@a.txt"]).await;
}

async fn before(machine: &Machine, repository: RepositorySource, base: Option<&str>) -> Result<Vec<String>> {
    let search = Search { limit: 10, folders: true, ..Search::default() };
    let content = FindInRepository { repository, base: base.map(Into::into), search };
    let found = machine.hub.live.ask::<FoundFiles>(machine.id, FIND_IN_REPOSITORY, &content, SOON).await;
    found.map(|found| found.paths)
}

#[tokio::test]
async fn files_are_found_before_there_is_a_workspace() {
    let (machine, folder, id) = with_repository().await;
    git(&folder, &["checkout", "--quiet", "-b", "other"]).await;
    fs::create_dir(folder.join("src")).await.unwrap();
    fs::write(folder.join("src/new.txt"), "x").await.unwrap();
    git(&folder, &["add", "."]).await;
    git(&folder, &["commit", "--quiet", "--message", "more"]).await;
    git(&folder, &["checkout", "--quiet", "main"]).await;
    fs::write(folder.join("unsaved.txt"), "x").await.unwrap();

    let own = RepositorySource {
        id,
        url: None,
        folder: Some(folder.to_str().unwrap().into()),
        without_fetch: false,
    };
    assert_eq!(
        before(&machine, own.clone(), None).await.unwrap(),
        ["a.txt"],
        "work doesn't start with the rest"
    );
    assert_eq!(before(&machine, own.clone(), Some("other")).await.unwrap(), ["src/", "a.txt", "src/new.txt"]);
    let missing = before(&machine, own, Some("nothing")).await;
    assert_eq!(missing.unwrap_err().code(), "base_missing");

    let elsewhere = RepositorySource {
        id,
        url: Some("https://example.com/app.git".into()),
        folder: None,
        without_fetch: false,
    };
    let none = before(&machine, elsewhere.clone(), None).await;
    assert_eq!(none.unwrap_err().code(), "no_copy_on_machine");
    downloaded(&machine, id, &folder).await;
    assert_eq!(before(&machine, elsewhere, None).await.unwrap(), ["a.txt"], "no file of it is on the disk");
}

/// The copy that the runner makes, without files.
async fn downloaded(machine: &Machine, id: RepositoryId, from: &Path) {
    let to = machine.setup.home.join("repositories").join(id.to_string());
    fs::create_dir_all(to.parent().unwrap()).await.unwrap();
    git(from, &["clone", "--quiet", "--no-checkout", ".", to.to_str().unwrap()]).await;
}

#[tokio::test]
async fn a_folder_is_found_only_if_it_is_wanted() {
    let (machine, agent, folder) = worker("").await;
    fs::create_dir(folder.join("src")).await.unwrap();
    fs::write(folder.join("src/a.rs"), "x").await.unwrap();
    let workspace = crate::support::workspace_of(&machine, agent).await.id;
    for (folders, expected) in [(true, vec!["src/", "src/a.rs"]), (false, vec!["src/a.rs"])] {
        let search = Search { text: "src".into(), limit: 10, folders };
        let content = FindFiles { workspace, search };
        let found = machine.hub.live.ask::<FoundFiles>(machine.id, FIND_FILES, &content, SOON).await;
        assert_eq!(found.unwrap().paths, expected);
    }
}
