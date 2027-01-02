//! What the hub remembers of work that a machine saved. With a real machine, it is tested in the runner.

use huxflux_files::{Who, save_file};
use huxflux_kernel::{FileHash, MachineId};
use huxflux_protocol::{SavedFile, SavedWork};
use huxflux_workspaces::{Rescue, SavedCopy, work_in};

use crate::support::{Place, ready_place};

pub(crate) fn answer(pieces: &[&str], hash: Option<FileHash>) -> SavedWork {
    let file = hash.map(|hash| SavedFile { hash, name: "a".into(), size: 7 });
    SavedWork {
        pieces: pieces.iter().map(|&piece| piece.into()).collect(),
        file,
        left_out: Vec::new(),
        now: None,
    }
}

async fn file(place: &Place, content: &'static [u8], owner: Who) -> FileHash {
    let files = place.hub.files.clone();
    let save = move |tx: &mut huxflux_store::Tx<'_>| save_file(tx, &files, content, owner, "test");
    place.hub.write(save).await.unwrap().hash
}

async fn saved(place: &Place) -> Vec<SavedCopy> {
    let id = place.workspace;
    place.hub.read(move |connection| work_in(connection, id)).await.saved
}

async fn save_spare(place: &mut Place, rescue: &Rescue, machine: MachineId, hash: FileHash) {
    let answers = async {
        place.runner.answer(&answer(&["x"], Some(hash))).await;
        place.runner.answer(&answer(&[], None)).await;
    };
    let (saved, ()) = tokio::join!(rescue.save_spare(machine), answers);
    saved.unwrap();
}

#[tokio::test]
async fn a_file_that_the_machine_did_not_send_is_refused() {
    let mut place = ready_place().await;
    let hash = file(&place, b"private", Who::User).await;
    let rescue = place.rescue();
    let answer = answer(&["x"], Some(hash));
    let (refused, _) = tokio::join!(rescue.save(place.machine), place.runner.answer(&answer));
    assert_eq!(refused.unwrap_err().code(), "file_not_found", "it may only pass on its own");
    assert_eq!(saved(&place).await, []);
}

#[tokio::test]
async fn a_spare_one_is_seen_only_if_it_is_needed() {
    let mut place = ready_place().await;
    let (machine, rescue) = (place.machine, place.rescue());
    let hash = file(&place, b"work", Who::Machine(machine)).await;
    save_spare(&mut place, &rescue, machine, hash).await;
    assert_eq!(saved(&place).await, []);
    rescue.settle_spares(machine, false).await.unwrap();
    rescue.settle_spares(machine, true).await.unwrap();
    assert_eq!(saved(&place).await, [], "it is gone");

    save_spare(&mut place, &rescue, machine, hash).await;
    rescue.settle_spares(machine, true).await.unwrap();
    rescue.settle_spares(machine, false).await.unwrap();
    let copies = saved(&place).await;
    assert_eq!((copies.len(), copies[0].file.hash), (1, hash), "it counts, so it stays");
}
