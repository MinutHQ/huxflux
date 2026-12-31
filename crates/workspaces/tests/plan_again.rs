use huxflux_files::{Who, save_file, use_file};
use huxflux_kernel::{FileHash, MachineId};
use huxflux_policy::Caller;
use huxflux_protocol::{Moment, PREPARE_WORKSPACE, PrepareWorkspace, SavedWork, WorkspacePrepared};
use huxflux_store::Tx;
use huxflux_workspaces::{
    WorkspaceState, begin_workspace, delete_saved_work, forget_old_work, plan_again, work_in,
};

use crate::{
    keep_saved_work::answer,
    support::{Place, load, ready_place},
};

fn moment() -> Moment {
    Moment { revision: "c".into(), files: "f".into() }
}

/// Saves two files in two rounds. The first has the unfinished files.
async fn saved() -> (Place, [FileHash; 2]) {
    let mut place = ready_place().await;
    let mut hashes = Vec::new();
    for (piece, content) in [("f", b"one"), ("g", b"two")] {
        let (files, machine) = (place.hub.files.clone(), place.machine);
        let save = move |tx: &mut Tx<'_>| save_file(tx, &files, content, Who::Machine(machine), "test");
        let hash = place.hub.write(save).await.unwrap().hash;
        let rescue = place.rescue();
        let now = Some(moment());
        let answers = async {
            place.runner.answer(&SavedWork { now: now.clone(), ..answer(&[piece], Some(hash)) }).await;
            place.runner.answer(&SavedWork { now, ..answer(&[], None) }).await;
        };
        tokio::join!(rescue.save(machine), answers).0.unwrap();
        hashes.push(hash);
    }
    (place, hashes.try_into().unwrap())
}

async fn move_to(place: &Place, machine: MachineId) -> bool {
    let id = place.workspace;
    place.hub.write(move |tx| plan_again(tx, id, machine, "other")).await.unwrap()
}

async fn prepared(place: &Place, machine: MachineId) -> PrepareWorkspace {
    let id = place.workspace;
    place.hub.write(move |tx| begin_workspace(tx, id)).await.unwrap();
    let mut runner = place.hub.connect(machine).await;
    let (command, prepare) = runner.expect(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
    runner.pending().await;
    prepare
}

#[tokio::test]
async fn the_saved_work_goes_to_the_new_machine_which_may_read_it() {
    let (place, [first, second]) = saved().await;
    let machine = place.hub.pair().await;
    assert!(move_to(&place, machine).await);
    let known = load(&place.hub, place.workspace).await;
    assert_eq!((known.state, known.machine, known.folder), (WorkspaceState::Planned, machine, None));

    let prepare = prepared(&place, machine).await;
    assert_eq!((prepare.workspace, prepare.line.as_deref()), (place.workspace, Some("a")));
    let restore = prepare.restore.unwrap();
    assert_eq!(restore.was, moment());
    let hashes: Vec<_> = restore.files.iter().map(|file| file.hash).collect();
    assert_eq!(hashes, [first, second], "the one with the unfinished files is first");
    let reads = move |tx: &mut Tx<'_>| use_file(tx, Who::Machine(machine), first, &[], "test").map(drop);
    place.hub.write(reads).await.unwrap();

    // Once it is there, the machine has the newest work.
    assert_eq!(load(&place.hub, place.workspace).await.state, WorkspaceState::Ready);
    assert!(!move_to(&place, machine).await);
}

#[tokio::test]
async fn what_is_still_needed_stays_but_the_user_decides() {
    let (place, _) = saved().await;
    let (id, machine) = (place.workspace, place.machine);
    assert!(move_to(&place, machine).await);
    place.hub.write(|tx| forget_old_work(tx, i64::MAX)).await.unwrap();
    let copies = place.hub.read(move |connection| work_in(connection, id)).await.saved;
    assert_eq!(copies.len(), 2, "its agent still waits for them");
    let needed = copies.iter().find(|copy| copy.pieces == ["f"]).unwrap().id;
    place.hub.write(move |tx| delete_saved_work(tx, Caller::User, needed)).await.unwrap();
    let prepare = prepared(&place, machine).await;
    assert_eq!((prepare.restore, prepare.from.as_deref()), (None, Some("a")), "it starts from its line");
    place.hub.write(|tx| forget_old_work(tx, i64::MAX)).await.unwrap();
    assert_eq!(place.hub.read(move |connection| work_in(connection, id)).await.saved, []);
}

#[tokio::test]
async fn what_was_published_later_is_newer_than_the_saved_work() {
    for (later_ms, is_used) in [(1_000, true), (120_000, false)] {
        let (place, _) = saved().await;
        let id = place.workspace;
        let at_ms = place.hub.store.clock.now().as_millisecond() + later_ms;
        let sql = "INSERT INTO workspaces_published (workspace, address, line, revision, at_ms)
                   VALUES (?1, 'x', 'a', 'd', ?2)";
        let publish = move |tx: &mut Tx<'_>| {
            tx.connection().execute(sql, (id.to_string(), at_ms)).unwrap();
            Ok(())
        };
        place.hub.write(publish).await.unwrap();
        let machine = place.hub.pair().await;
        assert_eq!(move_to(&place, machine).await, is_used, "{later_ms}");
        assert_eq!(prepared(&place, machine).await.restore.is_some(), is_used, "a machine can report late");
    }
}
