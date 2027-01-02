//! One choice became two. Nobody may have more access after the upgrade than before.

use std::{path::Path, time::Duration};

use huxflux_access::rights;
use huxflux_kernel::{AgentId, ConnectionId, MachineId, ProfileId, Supervisor};
use huxflux_policy::Subject;
use huxflux_profiles::{Access, access_of};
use huxflux_protocol::{AccessLevel, Browser, Limits, RunsIn};
use huxflux_sandboxes::sandboxes;
use huxflux_store::{Migration, Store};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const CHOICES: [(&str, RunsIn, AccessLevel); 4] = [
    ("as_you", RunsIn::Machine, AccessLevel::Full),
    ("restricted", RunsIn::Machine, AccessLevel::Limited),
    ("local_sandbox", RunsIn::LocalSandbox, AccessLevel::Limited),
    ("cloud_sandbox", RunsIn::CloudSandbox, AccessLevel::Limited),
];

/// Each with the version that made two choices of one.
fn migrations(is_upgraded: bool) -> Vec<Migration> {
    let all = [
        (huxflux_policy::MIGRATIONS, u32::MAX),
        (huxflux_profiles::MIGRATIONS, 7),
        (huxflux_access::MIGRATIONS, 4),
        (huxflux_machines::MIGRATIONS, 6),
        (huxflux_sandboxes::MIGRATIONS, 7),
    ];
    let before = |(all, version): (&[Migration], u32)| {
        all.iter().filter(move |one| is_upgraded || one.version < version).copied().collect::<Vec<_>>()
    };
    all.into_iter().flat_map(before).collect()
}

async fn open<T: Send + 'static>(
    path: &Path,
    is_upgraded: bool,
    work: impl FnOnce(&Connection) -> huxflux_kernel::Result<T> + Send + 'static,
) -> T {
    let (store, service) = Store::open(path, &migrations(is_upgraded)).unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let running = tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(async {
        stopped.await.ok();
    }));
    let done = store.write(move |tx| work(tx.connection())).await.unwrap();
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
    done
}

fn earlier_rights(isolation: &str) -> String {
    json!({
        "repositories": [], "machines": [], "harnesses": [], "workers": 1, "tokens": 1,
        "access": { "isolation": isolation, "profile": null, "browser": true },
    })
    .to_string()
}

#[tokio::test]
async fn nobody_has_more_access_after_the_upgrade() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hub.db");
    let (agents, keys) = (CHOICES.map(|_| AgentId::generate()), CHOICES.map(|_| ConnectionId::generate()));
    let (machine, profile) = (MachineId::generate(), ProfileId::generate());
    let save = move |connection: &Connection| {
        connection.execute(
            "INSERT INTO profiles (id, name, content) VALUES (?1, 'A', '{}')",
            [profile.to_string()],
        )?;
        connection.execute(
            "INSERT INTO machines (id, name, token_hash, created_at_ms, isolation) VALUES (?1, 'A', 'x', 1, '[{}]')",
            [machine.to_string()],
        )?;
        for (((isolation, ..), agent), key) in CHOICES.iter().zip(agents).zip(keys) {
            connection.execute(
                "INSERT INTO profiles_access (scope, isolation, profile, browser) VALUES (?1, ?2, ?3, 1)",
                params![agent.to_string(), isolation, profile.to_string()],
            )?;
            connection.execute(
                "INSERT INTO access_connections (id, name, token_hash, rights, created_at_ms) VALUES (?1, 'A', ?1, ?2, 1)",
                params![key.to_string(), earlier_rights(isolation)],
            )?;
            let mut limits = serde_json::to_value(Limits { read: vec!["~/a".into()], ..Limits::default() })?;
            let fields = limits.as_object_mut().unwrap();
            fields.retain(|name, _| name != "runs_in" && name != "level");
            fields.insert("isolation".into(), (*isolation).into());
            let waiting = json!({ "limits": limits, "text": "x" });
            connection.execute(
                "INSERT INTO machines_commands (id, machine, kind, data) VALUES (?1, ?2, 'start_turn', ?3)",
                params![isolation, machine.to_string(), waiting.to_string()],
            )?;
        }
        connection.execute(
            "INSERT INTO machines_commands (id, machine, kind, data) VALUES ('other', ?1, 'x', '{\"a\":1}')",
            [machine.to_string()],
        )?;
        for kind in ["docker", "modal"] {
            connection.execute(
                "INSERT INTO sandboxes (id, machine, name, kind, image, is_wanted) VALUES (?1, ?2, 'A', ?3, 'i', 0)",
                params![huxflux_kernel::SandboxId::generate().to_string(), MachineId::generate().to_string(), kind],
            )?;
        }
        Ok(())
    };
    open(&path, false, save).await;

    let read = move |connection: &Connection| {
        for (((isolation, runs_in, level), agent), key) in CHOICES.into_iter().zip(agents).zip(keys) {
            let access = access_of(connection, Subject { agent, project: None })?;
            assert_eq!(access, Access { runs_in, level, profile: Some(profile), browser: Browser::Own });
            let access = rights(connection, key)?.access;
            assert_eq!(access, Access { runs_in, level, profile: None, browser: Browser::Own });
            let sql = "SELECT data FROM machines_commands WHERE id = ?1";
            let data: String = connection.query_row(sql, [isolation], |row| row.get(0))?;
            let data: Value = serde_json::from_str(&data)?;
            let expected = Limits { runs_in, level, read: vec!["~/a".into()], ..Limits::default() };
            assert_eq!(serde_json::from_value::<Limits>(data["limits"].clone())?, expected);
            assert_eq!((&data["limits"]["isolation"], &data["text"]), (&Value::Null, &json!("x")));
        }
        let sql = "SELECT data FROM machines_commands WHERE id = 'other'";
        assert_eq!(connection.query_row(sql, [], |row| row.get::<_, String>(0))?, "{\"a\":1}");
        let mut known: Vec<_> =
            sandboxes(connection)?.into_iter().map(|one| (one.kind, one.runs_in, one.level)).collect();
        known.sort_by(|one, other| one.0.cmp(&other.0));
        let expected = [
            ("docker".to_owned(), RunsIn::LocalSandbox, AccessLevel::Limited),
            ("modal".to_owned(), RunsIn::CloudSandbox, AccessLevel::Limited),
        ];
        assert_eq!(known, expected);
        Ok(())
    };
    open(&path, true, read).await;
}
