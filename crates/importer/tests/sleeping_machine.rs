//! Chats on a sandbox that is paused.

use huxflux_importer::{WhichChats, saved_chats};
use huxflux_kernel::{Account, SandboxId};
use huxflux_sandboxes::{Stage, sandboxes};
use huxflux_store::Tx;

use crate::{
    import_chats::{pick, picked, serve},
    support::World,
};

async fn asleep() -> World {
    let world = World::new().await;
    let (id, machine) = (SandboxId::generate().to_string(), world.machine);
    let paused = move |tx: &mut Tx<'_>| {
        let sql = "INSERT INTO sandboxes (id, machine, name, kind, image, is_wanted, stage, left_ms)
                   VALUES (?1, ?2, 'Box', 'none', 'image', 0, 'paused', 5)";
        Ok(tx.connection().execute(sql, [id, machine.to_string()])?)
    };
    world.hub.write(paused).await.unwrap();
    world
}

#[tokio::test]
async fn looking_for_chats_wakes_it() {
    let world = asleep().await;
    for _ in 0..2 {
        let which = WhichChats { harness: "claude".into(), account: Account::First, after: None, text: None };
        let refused = saved_chats(&world.hub.store, &world.hub.live, world.machine, which).await;
        assert_eq!(refused.unwrap_err().code(), "sandbox_waking");
        assert_eq!(world.hub.read(sandboxes).await[0].stage, Stage::Waking);
    }
}

#[tokio::test]
async fn so_does_an_import() {
    let world = asleep().await;
    let mut events = world.hub.store.subscribe();
    let (_stop, _ended) = serve(&world);
    pick(&world, vec![picked("a")]).await;
    while events.recv().await.unwrap().kind != "sandbox.waking" {}
    assert_eq!(world.hub.read(sandboxes).await[0].stage, Stage::Waking);
}
