use huxflux_kernel::Supervisor;
use huxflux_store::{Migration, Store};
use std::{path::Path, time::Duration};
use tokio::sync::oneshot;

async fn open(path: &Path, own: &[Migration], sql: &'static str) -> i64 {
    let (store, service) = Store::open(path, own).unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let running = Supervisor::new(Duration::from_secs(5)).with(service).run(async {
        stopped.await.ok();
    });
    let running = tokio::spawn(running);
    store.write(move |tx| Ok(tx.connection().execute_batch(sql)?)).await.unwrap();
    let read = store.read(|connection| {
        Ok(connection.query_row("SELECT count(*) FROM usage_hours", [], |row| row.get(0))?)
    });
    let read = read.await.unwrap();
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
    read
}

#[tokio::test]
async fn what_was_used_before_belongs_to_the_first_account() {
    let all = huxflux_usage::MIGRATIONS;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hub.db");
    let before = "INSERT INTO usage_hours (agent, project, machine, harness, hour, turns, turns_counted, total, output)
            VALUES ('a', '', 'm', 'h', 5, 3, 2, 1000, 40), ('a', 'p', 'm', 'h', 5, 1, 0, NULL, NULL);
        INSERT INTO usage_costs (agent, project, machine, harness, hour, currency, micros)
            VALUES ('a', '', 'm', 'h', 5, 'USD', 7);
        INSERT INTO usage_turns (turn, agent, harness, hour, project) VALUES ('t', 'a', 'h', 5, '');
        INSERT INTO usage_limits (machine, harness, pools, reported_at_ms) VALUES ('m', 'h', '[]', 9);";
    assert_eq!(open(&path, &all[..1], before).await, 2);
    let check = "CREATE TEMP TABLE found (ok INTEGER CHECK (ok = 1));
        INSERT INTO found SELECT count(*) FROM usage_hours WHERE account = 'first' AND project = '' AND hour = 5
            AND turns = 3 AND turns_counted = 2 AND total = 1000 AND output = 40 AND input IS NULL;
        INSERT INTO found SELECT count(*) FROM usage_costs WHERE account = 'first' AND currency = 'USD' AND micros = 7;
        INSERT INTO found SELECT count(*) FROM usage_turns WHERE account = 'first' AND turn = 't';
        INSERT INTO found SELECT count(*) FROM usage_limits
            WHERE account = 'first' AND pools = '[]' AND reported_at_ms = 9;";
    assert_eq!(open(&path, all, check).await, 2);
}
