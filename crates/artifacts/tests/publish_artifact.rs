use std::{
    collections::{BTreeMap, BTreeSet},
    iter::repeat_n,
};

use crate::support::{Maker, User, hub, load, maker, run, titled, uses};
use huxflux_access::{Rights, add_connection};
use huxflux_agents::{NewAgent, create_agent};
use huxflux_artifacts::{
    ArtifactSettings, Filter, NewVersion, artifact, artifact_with_number, artifacts, made_since, manifest,
    publish_artifact, set_artifact_settings,
};
use huxflux_commonartifacts::Manifest;
use huxflux_kernel::{FileHash, ProjectId};
use huxflux_policy::{Attempted, Caller};
use huxflux_profiles::Access;

#[tokio::test]
async fn a_new_version_continues_the_one_it_names() {
    let hub = hub();
    let maker = maker(&hub).await;
    let files = maker
        .send(
            &hub,
            &[("out/index.html", b"<b>1</b>"), ("out/a.png", b"\x89PNG\r\n\x1a\n"), ("out/b.png", b"no")],
        )
        .await;
    let first = maker.publish(&hub, NewVersion { files: files.clone(), ..titled("Sales") }).await.unwrap();
    assert_eq!((first.number, first.version, first.is_new), (1, 1, true));

    let second = maker.next(&hub, first.id, 1, "<b>2</b>").await.unwrap();
    assert_eq!((second.id, second.number, second.version), (first.id, 1, 2));
    assert_eq!(maker.next(&hub, first.id, 1, "<b>3</b>").await, Err("artifact_changed"));

    let details = load(&hub, first.id).await;
    assert_eq!((details.artifact.version, details.artifact.kind.as_str()), (2, "html"));
    assert_eq!((details.artifact.agent, details.artifact.title.as_str()), (Some(maker.agent), "Sales"));
    assert_eq!(details.versions.iter().map(|version| version.number).collect::<Vec<_>>(), [1, 2]);
    let id = first.id;
    let (old, sealed) = hub.read(move |connection| manifest(connection, id, 1)).await;
    assert_eq!(
        (&sealed.id, Manifest::open(&sealed.id, &sealed.json)),
        (&details.versions[0].hash, Ok(old.clone()))
    );
    let packed: Vec<_> =
        old.files.iter().map(|file| (file.path.as_str(), file.media_type.as_str())).collect();
    let expected =
        [("index.html", "text/html"), ("a.png", "image/png"), ("b.png", "application/octet-stream")];
    assert_eq!(packed, expected);
    assert_eq!(old.made_by.unwrap().name, "worker");
    let events = hub.events_about(&format!("artifact:{id}")).await;
    assert_eq!(events, ["artifact.created", "artifact.versioned"]);
}

#[tokio::test]
async fn publishing_the_same_again_changes_nothing() {
    let hub = hub();
    let maker = maker(&hub).await;
    let first = maker.page(&hub, "1").await;
    let again = maker.page(&hub, "1").await;
    assert_eq!((again.id, again.version, again.is_new), (first.id, 1, false));
    let second = maker.next(&hub, first.id, 1, "2").await.unwrap();
    let again = maker.next(&hub, first.id, 1, "2").await.unwrap();
    assert_eq!((again.version, again.is_new), (second.version, false), "the answer was lost");
    assert_eq!(uses(&hub, FileHash::of(b"2")).await, 1);
    assert_eq!(maker.next(&hub, first.id, 1, "1").await, Err("artifact_changed"));
    let back = maker.next(&hub, first.id, 2, "1").await.unwrap();
    assert_eq!((back.version, back.is_new), (3, true), "an old version can come back");
}

#[tokio::test]
async fn of_two_changes_to_one_version_only_the_first_is_saved() {
    let hub = hub();
    let project = ProjectId::generate();
    let (one, two) = (maker(&hub).await.within(project), maker(&hub).await.within(project));
    let page = one.page(&hub, "0").await;
    let (first, second) = tokio::join!(one.next(&hub, page.id, 1, "one"), two.next(&hub, page.id, 1, "two"));
    let results = [first.is_ok(), second.is_ok()];
    assert_eq!(results.iter().filter(|saved| **saved).count(), 1);
    assert!([first.err(), second.err()].contains(&Some("artifact_changed")));
    let details = load(&hub, page.id).await;
    let winner = if results[0] { one.agent } else { two.agent };
    assert_eq!((details.artifact.version, details.versions[1].made_by), (2, Some(winner)));
    assert_eq!(details.artifact.agent, Some(one.agent), "it still belongs to who made it");
    let lost = if results[0] { "two" } else { "one" };
    assert_eq!(uses(&hub, FileHash::of(lost.as_bytes())).await, 0);
}

#[tokio::test]
async fn an_artifact_of_another_project_does_not_exist() {
    let hub = hub();
    let owner = maker(&hub).await.within(ProjectId::generate());
    let page = owner.page(&hub, "1").await;
    let id = page.id;
    for stranger in [maker(&hub).await, maker(&hub).await.within(ProjectId::generate())] {
        assert_eq!(stranger.next(&hub, id, 1, "2").await, Err("artifact_not_found"));
        let caller = stranger.caller();
        let found = hub.store.read(move |connection| artifact(connection, caller, id)).await;
        assert_eq!(found.unwrap_err().code(), "artifact_not_found");
        let found = hub.store.read(move |connection| artifact_with_number(connection, caller, 1)).await;
        assert_eq!(found.unwrap_err().code(), "artifact_not_found");
        let filter = Filter { agent: Some(owner.agent), project: owner.project, limit: 9, before: None };
        assert_eq!(hub.read(move |connection| artifacts(connection, caller, filter)).await, []);
    }
    let friend = maker(&hub).await.within(owner.project.unwrap()).caller();
    let filter = Filter { limit: 9, ..Filter::default() };
    assert_eq!(hub.read(move |connection| artifacts(connection, friend, filter)).await.len(), 1);
}

#[tokio::test]
async fn only_files_that_the_agents_own_machine_sent_can_be_used() {
    let hub = hub();
    let (one, two) = (maker(&hub).await, maker(&hub).await);
    let files = two.send(&hub, &[("a.md", b"secret")]).await;
    assert_eq!(one.publish(&hub, NewVersion { files, ..titled("a") }).await, Err("file_not_found"));
    let filter = Filter { limit: 9, ..Filter::default() };
    assert_eq!(hub.read(move |connection| artifacts(connection, User, filter)).await, []);
    assert_eq!(run(&hub, |tx| publish_artifact(tx, User, &titled("a"))).await, Err("agents_only"));
}

#[tokio::test]
async fn what_is_wrong_is_refused_and_leaves_nothing_behind() {
    let hub = hub();
    let maker = maker(&hub).await;
    let sent = maker.send(&hub, &[("a.md", b"a"), ("b.txt", b"b"), ("c/A.md", b"c"), ("c/a.md", b"d")]).await;
    let page = maker.page(&hub, "1").await;
    let some = |which: &[usize]| which.iter().map(|at| sent[*at].clone()).collect::<Vec<_>>();
    let renamed = |path: &str| {
        let mut files = some(&[0, 1]);
        files[0].path = path.into();
        NewVersion { files, ..titled("a") }
    };
    let new = |which: &[usize]| NewVersion { files: some(which), ..titled("a") };
    let many = NewVersion { files: repeat_n(sent[0].clone(), 501).collect(), ..titled("a") };
    let existing = NewVersion { artifact: Some(page.id), ..new(&[0]) };
    let kind = |kind: &str| Some(kind.to_owned());
    for (wrong, code) in [
        (new(&[]), "invalid_artifact"),
        (many, "invalid_artifact"),
        (new(&[0, 0]), "invalid_artifact"),
        (new(&[2, 3]), "invalid_artifact"),
        (renamed("../../etc/a.md"), "invalid_artifact"),
        (renamed("/etc/a.md"), "invalid_artifact"),
        (renamed("x/../a.md"), "invalid_artifact"),
        (renamed("a\\b.md"), "invalid_artifact"),
        (renamed("a\n.md"), "invalid_artifact"),
        (NewVersion { title: None, ..new(&[0]) }, "invalid_artifact"),
        (NewVersion { text: None, ..new(&[0]) }, "invalid_artifact"),
        (NewVersion { base: Some(1), ..new(&[0]) }, "invalid_artifact"),
        (NewVersion { kind: kind("simulator"), ..new(&[0]) }, "unknown_kind"),
        (NewVersion { kind: kind("html"), ..new(&[0]) }, "wrong_files"),
        (NewVersion { kind: kind("image"), ..new(&[0]) }, "wrong_files"),
        (existing.clone(), "base_missing"),
        (NewVersion { base: Some(2), ..existing.clone() }, "artifact_changed"),
        (NewVersion { base: Some(0), ..existing.clone() }, "wrong_files"),
        (NewVersion { base: Some(1), kind: kind("markdown"), ..existing }, "other_kind"),
    ] {
        assert_eq!(maker.publish(&hub, wrong.clone()).await, Err(code), "{wrong:?}");
    }
    for file in &sent {
        assert_eq!(uses(&hub, file.hash).await, 0);
    }
    assert_eq!(load(&hub, page.id).await.versions.len(), 1);
    let next = maker.publish(&hub, new(&[0])).await.unwrap();
    assert_eq!(next.number, 2, "failures use no number");
}

#[tokio::test]
async fn the_user_decides_how_large_a_version_can_be() {
    let hub = hub();
    let maker = maker(&hub).await;
    let small = ArtifactSettings { tools: true, max_mb: 1, hidden: vec![], name: String::new() };
    run(&hub, move |tx| set_artifact_settings(tx, User, &small)).await.unwrap();
    let half = vec![b'a'; 512 * 1024];
    let mut other = half.clone();
    other[0] = b'b';
    let mut files = maker.send(&hub, &[("a.txt", &half), ("b.txt", &other)]).await;
    maker.publish(&hub, NewVersion { files: files.clone(), ..titled("fits") }).await.unwrap();
    files.extend(maker.send(&hub, &[("c.txt", b"c")]).await);
    assert_eq!(maker.publish(&hub, NewVersion { files, ..titled("large") }).await, Err("too_large"));
}

#[tokio::test]
async fn an_agent_can_not_fill_the_hub() {
    let hub = hub();
    let maker = maker(&hub).await;
    let page = maker.page(&hub, "1").await;
    let id = page.id.to_string();
    let full = move |tx: &mut huxflux_store::Tx<'_>| {
        // Publishing 200 times would only take longer.
        tx.connection().execute("UPDATE artifacts SET version = 200 WHERE id = ?1", [&id])?;
        tx.connection().execute("UPDATE artifacts_versions SET number = 200 WHERE artifact = ?1", [&id])?;
        Ok(())
    };
    run(&hub, full).await.unwrap();
    assert_eq!(maker.next(&hub, page.id, 200, "2").await, Err("too_many_artifacts"));
    for number in 1..200 {
        maker.page(&hub, &format!("page {number}")).await;
    }
    let files = maker.send(&hub, &[("a.md", b"a")]).await;
    assert_eq!(maker.publish(&hub, NewVersion { files, ..titled("a") }).await, Err("too_many_artifacts"));
}

#[tokio::test]
async fn it_is_known_what_an_agent_made_and_when() {
    let hub = hub();
    let project = ProjectId::generate();
    let (one, two) = (maker(&hub).await.within(project), maker(&hub).await.within(project));
    let page = one.page(&hub, "1").await;
    two.next(&hub, page.id, 1, "2").await.unwrap();
    one.next(&hub, page.id, 2, "3").await.unwrap();
    two.next(&hub, page.id, 3, "4").await.unwrap();
    let made = async |agent, since| {
        let made = hub.read(move |connection| made_since(connection, agent, since)).await;
        made.into_iter().map(|made| (made.artifact.id, made.version)).collect::<Vec<_>>()
    };
    assert_eq!(made(one.agent, 0).await, [(page.id, 3)]);
    assert_eq!(made(two.agent, 0).await, [(page.id, 4)]);
    assert_eq!(made(one.agent, i64::MAX).await, []);
    assert_eq!(made(maker(&hub).await.agent, 0).await, []);
}

#[tokio::test]
async fn an_outside_agent_sees_only_what_was_made_for_it() {
    let hub = hub();
    let own = maker(&hub).await;
    let machine = own.machine;
    let rights = Rights {
        repositories: BTreeSet::new(),
        machines: BTreeSet::from([machine]),
        harnesses: BTreeSet::from(["claude".into()]),
        access: Access::default(),
        workers: 1,
        tokens: 1,
        projects: false,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    };
    let me =
        Caller::Outside(run(&hub, move |tx| add_connection(tx, User, "x", None, rights)).await.unwrap().0);
    let new = NewAgent {
        account: None,
        name: Some("helper".into()),
        message: None,
        harness: "claude".into(),
        machine,
        repository: None,
        base: None,
        project: None,
        direct: false,
        access: None,
        settings: BTreeMap::new(),
    };
    let Attempted::Done(agent) = run(&hub, move |tx| create_agent(tx, me, new)).await.unwrap() else {
        panic!()
    };
    let (theirs, first) = (own.page(&hub, "1").await, Maker { agent, ..own }.page(&hub, "2").await);
    let second = Maker { agent, ..own }.page(&hub, "3").await;
    let list = async |limit| {
        let filter = Filter { limit, ..Filter::default() };
        let found = hub.read(move |connection| artifacts(connection, me, filter)).await;
        found.into_iter().map(|one| one.id).collect::<Vec<_>>()
    };
    assert_eq!(list(10).await, [second.id, first.id]);
    assert_eq!(list(1).await, [second.id]);
    let read = async |id| {
        let read = hub.store.read(move |connection| artifact(connection, me, id)).await;
        read.map(drop).map_err(|error| error.code())
    };
    assert_eq!((read(first.id).await, read(theirs.id).await), (Ok(()), Err("artifact_not_found")));
}
