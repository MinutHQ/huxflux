//! What the hub remembers of work that a machine saved. With a real machine, it is tested in the runner.

use huxflux_files::{Who, save_file};
use huxflux_kernel::FileHash;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, SavedPlace, SavedWork, WorkspacePrepared};
use huxflux_workspaces::{Rescue, work_in};

use crate::support::{create, hub, on_line, repository};

#[tokio::test]
async fn a_file_that_the_machine_did_not_send_is_refused() {
    let hub = hub();
    let (machine, repository) = (hub.pair().await, repository(&hub).await);
    let mut runner = hub.connect(machine).await;
    let id = create(&hub, machine, on_line(repository, "a")).await.unwrap();
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w".into() }).await;
    let files = hub.files.clone();
    let private = move |tx: &mut huxflux_store::Tx<'_>| save_file(tx, &files, b"private", Who::User, "test");
    let hash = hub.write(private).await.unwrap().hash;
    assert_eq!(hash, FileHash::of(b"private"));

    let place = Some(SavedPlace::File { hash, name: "a".into(), size: 7 });
    let answer = SavedWork { pieces: vec!["x".into()], place, left_out: Vec::new() };
    let rescue = Rescue { store: hub.store.clone(), live: hub.live.clone(), max_bytes: 100 };
    let (saved, _) = tokio::join!(rescue.save(machine), runner.answer(&answer));
    assert_eq!(saved.unwrap_err().code(), "file_not_found", "it may only pass on its own");
    assert_eq!(hub.read(move |connection| work_in(connection, id)).await.saved, []);
}
