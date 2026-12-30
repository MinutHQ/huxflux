use huxflux_agents::{fetch_file, files};
use huxflux_files::Who;
use huxflux_policy::Caller;
use huxflux_protocol::{Attachment, FETCH_FILE, FetchFile};

use crate::support::{as_agent, can_read, create, hub, load, ready_agent, upload};

#[tokio::test]
async fn the_user_gets_a_file_from_the_agents_machine() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let known = load(&hub, agent).await;
    let id = hub.write(move |tx| fetch_file(tx, Caller::User, agent, "out/a.pdf")).await.unwrap();
    let (command, fetch) = runner.expect::<FetchFile>(FETCH_FILE).await;
    assert_eq!((fetch.workspace, fetch.path.as_str()), (known.workspace, "out/a.pdf"));
    let hash = upload(&hub, b"%PDF", Who::Machine(known.machine)).await;
    assert!(!can_read(&hub, Who::User, hash).await);
    // The hub knows the file itself, so what the machine says about it doesn't count.
    let sent = Attachment { hash, name: "a.pdf".into(), size: 0, media_type: Some("text/html".into()) };
    runner.done(command, &sent).await;

    let file = hub.read(move |connection| files(connection, agent)).await.remove(0);
    assert_eq!((file.id, file.failure), (id, None));
    assert_eq!(file.file, Some(Attachment { size: 4, media_type: None, ..sent }));
    assert!(can_read(&hub, Who::User, hash).await);
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "agent.file_changed").count(), 2);
}

#[tokio::test]
async fn a_failure_is_shown_and_a_file_of_another_machine_is_not_given_away() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let secret = upload(&hub, b"secret", Who::Machine(hub.pair().await)).await;
    for path in ["missing", "stolen"] {
        hub.write(move |tx| fetch_file(tx, Caller::User, agent, path)).await.unwrap();
    }
    let (command, _) = runner.expect::<FetchFile>(FETCH_FILE).await;
    runner.fail(command, "file_missing").await;
    let (command, _) = runner.expect::<FetchFile>(FETCH_FILE).await;
    let stolen = Attachment { hash: secret, name: "x".into(), size: 6, media_type: None };
    runner.done(command, &stolen).await;
    let files = hub.read(move |connection| files(connection, agent)).await;
    assert_eq!(files[1].failure.as_ref().unwrap().code, "file_missing");
    assert_eq!(files[0].failure.as_ref().unwrap().code, "file_not_found");
    assert_eq!(files[0].file, None);
}

#[tokio::test]
async fn only_the_user_and_only_once_there_is_a_workspace() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let by_agent = hub.write(move |tx| fetch_file(tx, as_agent(agent), agent, "a")).await;
    assert!(by_agent.is_err());
    let new = create(&hub, Caller::User, hub.pair().await).await;
    let too_early = hub.write(move |tx| fetch_file(tx, Caller::User, new, "a")).await;
    assert_eq!(too_early.unwrap_err().code(), "no_workspace");
}
