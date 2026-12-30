use std::{path::Path, time::Duration};

use huxflux_agents::{Message, waiting_messages};
use huxflux_kernel::{AgentId, Supervisor};
use huxflux_store::{Migration, Store};
use tokio::sync::oneshot;

/// Opens the database with these migrations, and returns the columns of a table after running `sql`.
async fn open(path: &Path, own: &[Migration], sql: String, agent: AgentId) -> (String, Option<Message>) {
    let before = [
        huxflux_policy::MIGRATIONS,
        huxflux_profiles::MIGRATIONS,
        huxflux_access::MIGRATIONS,
        huxflux_machines::MIGRATIONS,
        huxflux_sandboxes::MIGRATIONS,
        huxflux_files::MIGRATIONS,
        huxflux_workspaces::MIGRATIONS,
        huxflux_tools::MIGRATIONS,
        own,
    ];
    let (store, service) = Store::open(path, &before.concat()).unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let running = Supervisor::new(Duration::from_secs(5)).with(service).run(async {
        stopped.await.ok();
    });
    let running = tokio::spawn(running);
    store.write(move |tx| Ok(tx.connection().execute_batch(&sql)?)).await.unwrap();
    let is_newest = own.len() == huxflux_agents::MIGRATIONS.len();
    let read = store.read(move |connection| {
        let sql = "SELECT group_concat(name, ' ') FROM pragma_table_info('agents_messages')";
        let columns = connection.query_row(sql, [], |row| row.get(0))?;
        let messages = if is_newest { waiting_messages(connection, agent)? } else { Vec::new() };
        Ok((columns, messages.into_iter().next()))
    });
    let read = read.await.unwrap();
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
    read
}

#[tokio::test]
async fn a_message_survives_the_upgrade_from_every_earlier_version() {
    let all = huxflux_agents::MIGRATIONS;
    let agent = AgentId::generate();
    let folder = tempfile::tempdir().unwrap();
    let (newest, _) = open(&folder.path().join("new.db"), all, String::new(), agent).await;
    for version in 1..all.len() {
        let path = folder.path().join(format!("{version}.db"));
        let message = huxflux_kernel::EntryId::generate();
        let sql = format!(
            "INSERT INTO agents (id, name, harness, machine, workspace) VALUES ('{agent}', 'a', 'h', 'm', 'w');
             INSERT INTO agents_messages (id, agent, text, sent_at_ms) VALUES ('{message}', '{agent}', 'hi', 1);"
        );
        open(&path, &all[..version], sql, agent).await;
        let (columns, found) = open(&path, all, String::new(), agent).await;
        assert_eq!(columns, newest, "from version {version}");
        let found = found.unwrap();
        assert_eq!((found.id, found.text.as_str(), found.about), (message, "hi", None));
    }
}

#[tokio::test]
async fn a_conversation_continues_after_the_upgrade() {
    let all = huxflux_agents::MIGRATIONS;
    let agent = AgentId::generate();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hub.db");
    let sql = format!(
        "INSERT INTO agents (id, name, harness, machine, workspace, session, settings, offered_settings)
         VALUES ('{agent}', 'a', 'h', 'm', 'w', 's', '{{\"model\":1}}', '[2]');
         INSERT INTO agents_entries (position, id, agent, turn, kind) VALUES (7, 'e', '{agent}', 't', 'text');
         INSERT INTO agents_turns (id, agent, message, state, start_command) VALUES ('t', '{agent}', 'm', 'working', 'c');"
    );
    open(&path, &all[..7], sql, agent).await;
    let check = "CREATE TEMP TABLE found (ok INTEGER CHECK (ok = 1));
        INSERT INTO found SELECT count(*) FROM agents_harnesses WHERE harness = 'h' AND session = 's'
            AND seen = 7 AND settings = '{\"model\":1}' AND offered_settings = '[2]';
        INSERT INTO found SELECT count(*) FROM agents_turns WHERE harness = 'h' AND handover = 0;";
    open(&path, all, check.into(), agent).await;
}
