use huxflux_files::{Who, save_file};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_workspaces::{delete_saved_work, forget_old_work, work_in};

use crate::{
    keep_saved_work::answer,
    support::{Place, an_agent, ready_place},
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Returns how long the copy is kept from now on, and its ID.
async fn with_copy() -> (Place, i64, i64) {
    let mut place = ready_place().await;
    let (files, machine) = (place.hub.files.clone(), place.machine);
    let save = move |tx: &mut Tx<'_>| save_file(tx, &files, b"work", Who::Machine(machine), "test");
    let hash = place.hub.write(save).await.unwrap().hash;
    let rescue = place.rescue();
    let answers = async {
        place.runner.answer(&answer(&["x"], Some(hash))).await;
        place.runner.answer(&answer(&[], None)).await;
    };
    let (saved, ()) = tokio::join!(rescue.save(machine), answers);
    saved.unwrap();
    place.hub.write(|tx| huxflux_files::stop_using(tx, "test")).await.unwrap();
    let (id, end) = copies(&place).await.pop().unwrap();
    (place, id, end)
}

/// The ID and the end of each.
async fn copies(place: &Place) -> Vec<(i64, i64)> {
    let id = place.workspace;
    let work = place.hub.read(move |connection| work_in(connection, id)).await;
    work.saved.into_iter().map(|copy| (copy.id, copy.expires_at_ms)).collect()
}

/// How many things keep a file on the hub.
async fn uses(place: &Place) -> u32 {
    let count = "SELECT count(*) FROM files_uses";
    place.hub.read(|connection| Ok(connection.query_row(count, [], |row| row.get(0))?)).await
}

#[tokio::test]
async fn the_user_can_delete_it_and_its_file_goes_too() {
    let (place, id, _) = with_copy().await;
    let refused = place.hub.write(move |tx| delete_saved_work(tx, an_agent(), id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    assert_eq!((copies(&place).await.len(), uses(&place).await), (1, 1));
    for _ in 0..2 {
        place.hub.write(move |tx| delete_saved_work(tx, Caller::User, id)).await.unwrap();
        assert_eq!((copies(&place).await.len(), uses(&place).await), (0, 0));
    }
}

#[tokio::test]
async fn it_goes_by_itself_after_thirty_days() {
    let (place, _, end) = with_copy().await;
    let now = place.hub.store.clock.now().as_millisecond();
    assert!((end - now - 30 * DAY_MS).abs() < DAY_MS / 24, "{end}");
    place.hub.write(move |tx| forget_old_work(tx, end - 1)).await.unwrap();
    assert_eq!(copies(&place).await.len(), 1);
    place.hub.write(move |tx| forget_old_work(tx, end)).await.unwrap();
    assert_eq!((copies(&place).await.len(), uses(&place).await), (0, 0));
}
