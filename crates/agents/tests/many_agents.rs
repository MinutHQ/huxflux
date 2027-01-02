//! Lists must stay fast, however many chats there are.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

use crate::support::{hub, open, ready_agent, talk};
use huxflux_agents::{agent, agents, readings};
use huxflux_kernel::Result;
use rusqlite::{
    Connection,
    trace::{TraceEvent, TraceEventCodes},
};

const MANY: usize = 3000;

/// Each has a question that waits, a message in the queue and tokens it used.
const ADD: &str = "
    CREATE TEMP TABLE made AS WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 3000)
        SELECT printf('%032x', n) AS id FROM n;
    INSERT INTO agents (id, name, harness, machine, workspace)
        SELECT 'agt_' || made.id, 'n', harness, machine, 'wsp_' || made.id FROM made, agents;
    INSERT INTO agents_harnesses (agent, harness) SELECT 'agt_' || id, 'claude' FROM made;
    INSERT INTO agents_turns (id, agent, message, state)
        SELECT 'trn_' || id, 'agt_' || id, 'ent_' || id, 'waiting_for_user' FROM made;
    INSERT INTO agents_questions (id, turn, content, seq) SELECT 'req_' || id, 'trn_' || id, '{}', 7 FROM made;
    INSERT INTO agents_messages (id, agent, text, sent_at_ms) SELECT 'ent_' || id, 'agt_' || id, 'hi', 1 FROM made;
    INSERT INTO agents_tokens (agent, project, new, cached) SELECT 'agt_' || id, '', 5, 6 FROM made;";

fn queries<T>(
    connection: &Connection,
    count: &AtomicUsize,
    read: fn(&Connection) -> Result<T>,
) -> (T, usize) {
    count.store(0, Relaxed);
    let found = read(connection).unwrap();
    (found, count.load(Relaxed))
}

#[tokio::test]
async fn a_list_takes_as_many_queries_for_thousands_of_chats_as_for_one() {
    let hub = hub();
    let (first, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, first, "one").await;
    let path = "SELECT file FROM pragma_database_list WHERE name = 'main'";
    let path: String =
        hub.read(move |connection| Ok(connection.query_row(path, [], |row| row.get(0))?)).await;
    let mut own = Connection::open(path).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    let note = move |_: TraceEvent<'_>| {
        counter.fetch_add(1, Relaxed);
    };
    own.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(note)).unwrap();
    let (few, of_few) = (queries(&own, &count, agents), queries(&own, &count, readings));
    assert_eq!((few.0.len(), of_few.0.len()), (1, 1));
    assert!(few.1 > 0 && of_few.1 > 0, "nothing was counted");

    hub.write(|tx| Ok(tx.connection().execute_batch(ADD)?)).await.unwrap();
    let (many, of_many) = (queries(&own, &count, agents), queries(&own, &count, readings));
    assert_eq!((many.0.len(), of_many.0.len()), (MANY + 1, MANY + 1));
    assert_eq!((many.1, of_many.1), (few.1, of_few.1));

    open(&hub, first).await;
    let (all, readings) = (hub.read(agents).await, hub.read(readings).await);
    assert_eq!(all.iter().filter(|one| one.reading.unread).count(), MANY);
    for listed in all.iter().filter(|one| one.id == first).chain(all.iter().step_by(500)) {
        let id = listed.id;
        assert_eq!(&hub.read(move |connection| agent(connection, id)).await, listed);
        assert_eq!(readings[&id], listed.reading);
    }
}
