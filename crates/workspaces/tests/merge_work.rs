use crate::support::{an_agent, create, hub, on_line, repository};
use huxflux_kernel::{MachineId, MergeId, Result, WorkspaceId};
use huxflux_policy::{Answer, Attempted, Caller, Decision, answer_request};
use huxflux_protocol::{MERGE, Merge, MergeDone, PREPARE_WORKSPACE, PrepareWorkspace, WorkspacePrepared};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{MergeState, NewMerge, merge_work, merges};

async fn ready(hub: &Hub) -> (MachineId, WorkspaceId, Runner) {
    let (machine, repository) = (hub.pair().await, repository(hub).await);
    let id = create(hub, machine, on_line(repository, "a")).await.unwrap();
    assert_eq!(merge(hub, Caller::User, id, None).await.unwrap_err().code(), "workspace_not_ready");
    let mut runner = hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
    (machine, id, runner)
}

async fn merge(
    hub: &Hub,
    caller: Caller,
    id: WorkspaceId,
    revision: Option<&str>,
) -> Result<Attempted<MergeId>> {
    let new = NewMerge { into: "main".into(), revision: revision.map(Into::into), start: None };
    hub.write(move |tx| merge_work(tx, caller, id, new, vec![])).await
}

#[tokio::test]
async fn every_result_is_kept() {
    let hub = hub();
    let (_, id, mut runner) = ready(&hub).await;
    for number in 0..3 {
        assert!(matches!(merge(&hub, Caller::User, id, None).await, Ok(Attempted::Done(_))));
        let second = merge(&hub, Caller::User, id, None).await;
        assert_eq!(second.unwrap_err().code(), "already_merging");
        let (command, sent) = runner.expect::<Merge>(MERGE).await;
        assert_eq!(
            (sent.workspace, sent.into.as_str(), sent.message.as_str()),
            (id, "main", "Merge a into main")
        );
        match number {
            0 => runner.fail(command, "line_open").await,
            1 => runner.done(command, &MergeDone::Conflicts { paths: vec!["x".into()] }).await,
            _ => {
                let done = MergeDone::Merged { work: "1".into(), revision: "2".into() };
                runner.done(command, &done).await;
            }
        }
    }
    let [merged, conflicts, failed] = <[_; 3]>::try_from(hub.read(move |c| merges(c, id)).await).unwrap();
    assert_eq!(
        (merged.state, merged.work, merged.revision),
        (MergeState::Merged, Some("1".into()), Some("2".into()))
    );
    assert_eq!((conflicts.state, conflicts.conflicts), (MergeState::Conflicts, vec!["x".to_owned()]));
    assert_eq!((failed.state, failed.failure.unwrap().code), (MergeState::Failed, "line_open".to_owned()));
}

#[tokio::test]
async fn an_agent_needs_permission_for_exactly_one_revision() {
    let hub = hub();
    let (_, id, mut runner) = ready(&hub).await;
    let agent = an_agent();
    assert_eq!(merge(&hub, agent, id, None).await.unwrap_err().code(), "revision_missing");
    let Ok(Attempted::NotAllowed(Decision::WaitingForUser(request))) =
        merge(&hub, agent, id, Some("1")).await
    else {
        panic!("the user must be asked")
    };
    hub.write(move |tx| answer_request(tx, Caller::User, request, Answer::Approve)).await.unwrap();
    let other = merge(&hub, agent, id, Some("2")).await.unwrap();
    assert!(matches!(other, Attempted::NotAllowed(Decision::WaitingForUser(_))));
    assert_eq!(runner.pending().await.len(), 0);
    assert!(matches!(merge(&hub, agent, id, Some("1")).await, Ok(Attempted::Done(_))));
    assert_eq!(runner.expect::<Merge>(MERGE).await.1.revision.as_deref(), Some("1"));
}
