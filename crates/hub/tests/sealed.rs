//! A database from when secrets were saved as they are, and what happens without the key.

use std::path::Path;

use huxflux_hub::{Hub, Limits, Settings, forget_secrets};
use huxflux_kernel::{Result, Supervisor};
use huxflux_store::{Migration, Store};
use reqwest::Method;
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::support::{SOON, hub, local_client, start};

/// Made of words, so that only a hub that knows it takes it out of a report.
const PLANTED: &str = "planted-by-this-test";

/// Up to the step of each that encrypts.
fn earlier() -> Vec<Migration> {
    [
        huxflux_web::MIGRATIONS,
        huxflux_profiles::MIGRATIONS,
        huxflux_plugins::MIGRATIONS,
        huxflux_notifications::MIGRATIONS,
        huxflux_remote::MIGRATIONS,
        huxflux_connections::MIGRATIONS,
    ]
    .iter()
    .flat_map(|all| {
        let encrypts = |step: &Migration| step.sql.contains("seal(") || step.sql.contains("mark(");
        all.iter().take(all.iter().position(encrypts).unwrap()).copied()
    })
    .collect()
}

/// Of the hub's folder, without the files that are meant to have secrets.
fn files_with(folder: &Path, text: &str) -> Vec<String> {
    let files = std::fs::read_dir(folder).unwrap().map(|file| file.unwrap().path());
    let has_it = |file: &std::path::PathBuf| {
        std::fs::read(file).unwrap().windows(text.len()).any(|part| part == text.as_bytes())
    };
    files.filter(|file| file.is_file() && has_it(file)).map(|file| file.display().to_string()).collect()
}

fn plant(path: &Path) {
    drop(Store::open(path, &earlier()).unwrap());
    std::fs::remove_file(path.with_extension("key")).unwrap();
    let secret = |name: &str| format!("{PLANTED}-{name}");
    let connection = Connection::open(path).unwrap();
    connection.pragma_update(None, "foreign_keys", false).unwrap();
    connection.pragma_update(None, "secure_delete", false).unwrap();
    connection.execute_batch("DROP TABLE vault; PRAGMA user_version = 0;").unwrap();
    let content = r#"{"name":"A","hosts":["a.dev"],"sent_as":"bearer"}"#;
    let id = huxflux_kernel::CredentialId::generate().to_string();
    let sql =
        "INSERT INTO profiles_credentials (id, name, content, secret, version) VALUES (?1, ?2, ?3, ?4, 1)";
    connection.execute(sql, [&id, "A", content, &secret("credential")]).unwrap();
    connection.execute(sql, ["old", "B", content, &secret("deleted").repeat(200)]).unwrap();
    connection.execute("DELETE FROM profiles_credentials WHERE id = 'old'", []).unwrap();
    let sql = "INSERT INTO plugins_secrets (plugin, name, value) VALUES ('p', 'KEY', ?1)";
    connection.execute(sql, [secret("plugin")]).unwrap();
    let device = huxflux_kernel::DeviceId::generate().to_string();
    let sql = "INSERT INTO notifications_devices (id, name, way, address, can_take_back, added_at_ms)
               VALUES (?1, 'Hook', 'webhook', ?2, 0, 0)";
    connection.execute(sql, [&device, &json!({ "secret": secret("webhook") }).to_string()]).unwrap();
    let sql = "INSERT INTO remote_relay (only_one, url, token, refresh, account, signed_out)
               VALUES (1, 'http://127.0.0.1:9', ?1, ?2, 'me', 0)";
    connection.execute(sql, [secret("token"), secret("refresh")]).unwrap();
    let sql = "INSERT INTO remote_ended (refresh, url, since_ms) VALUES (?1, 'http://127.0.0.1:9', ?2)";
    connection.execute(sql, rusqlite::params![secret("ended"), 1_i64 << 45]).unwrap();
    let sql =
        "INSERT INTO remote_outside (only_one, is_on, issuer, account) VALUES (1, 0, 'https://a.dev', ?1)";
    connection.execute(sql, [secret("account")]).unwrap();
    let sql = "INSERT INTO remote_certificates (serial, name, from_ms, ends_at_ms, key) VALUES ('1', 'a', 0, 0, ?1)";
    connection.execute(sql, [secret("certificate")]).unwrap();
    let sql = "INSERT INTO connections_callbacks (connection, request, id, url, proof)
               VALUES ('c', 'r', 'i', ?1, ?2)";
    connection.execute(sql, [secret("url"), secret("proof")]).unwrap();
    let sql =
        "INSERT INTO web_replies (sender, key, fingerprint, reply, at_ms) VALUES ('s', 'k', ?1, '{}', ?2)";
    connection.execute(sql, rusqlite::params![secret("fingerprint"), 1_i64 << 45]).unwrap();
}

const SAVED: [(&str, &str); 10] = [
    ("credential", "SELECT unseal(secret, id) FROM profiles_credentials"),
    ("plugin", "SELECT unseal(value, plugin || ':' || name) FROM plugins_secrets"),
    ("webhook", "SELECT unseal(address, id) FROM notifications_devices"),
    ("token", "SELECT unseal(token, 'relay-token') FROM remote_relay"),
    ("refresh", "SELECT unseal(refresh, 'relay-refresh') FROM remote_relay"),
    ("ended", "SELECT unseal(refresh, 'ended') FROM remote_ended"),
    ("account", "SELECT unseal(account, 'outside-account') FROM remote_outside"),
    ("certificate", "SELECT unseal(key, serial) FROM remote_certificates"),
    ("url", "SELECT unseal(url, request || ':' || id) FROM connections_callbacks"),
    ("proof", "SELECT unseal(proof, request || ':' || id) FROM connections_callbacks"),
];

#[tokio::test]
async fn everything_secret_in_an_earlier_database_is_encrypted_and_still_there() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("hub.db");
    plant(&path);
    assert_ne!(files_with(folder.path(), PLANTED), [""; 0]);
    let now = [
        huxflux_web::MIGRATIONS,
        huxflux_profiles::MIGRATIONS,
        huxflux_plugins::MIGRATIONS,
        huxflux_notifications::MIGRATIONS,
        huxflux_remote::MIGRATIONS,
        huxflux_connections::MIGRATIONS,
    ];
    let (store, service) = Store::open(&path, &now.concat()).unwrap();
    assert_eq!(files_with(folder.path(), PLANTED), [""; 0], "also what was deleted long ago");
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = Supervisor::new(SOON).with(service).run(async { stopped.await.unwrap() });
    let running = tokio::spawn(running);
    for (name, sql) in SAVED {
        let found = store.read(move |connection| Ok(connection.query_row(sql, [], |row| row.get(0))?)).await;
        let found: String = found.unwrap();
        assert!(found.contains(&format!("{PLANTED}-{name}")), "{name}");
    }
    let mark = "SELECT fingerprint = mark(?1) FROM web_replies";
    let given = format!("{PLANTED}-fingerprint");
    let is_marked: Result<bool> =
        store.read(move |connection| Ok(connection.query_row(mark, [given], |row| row.get(0))?)).await;
    assert!(is_marked.unwrap());
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
    drop(store);

    let hub = start(folder.path().into()).await;
    let client = local_client(&hub, &folder).await;
    let known = client.get("/v1/credentials").await.1;
    assert_eq!((&known[0]["name"], &known[0]["needs_secret"]), (&json!("A"), &json!(false)));
    hub.end().await;
    assert_eq!(files_with(folder.path(), PLANTED), [""; 0]);
}

async fn refusal(home: &Path) -> String {
    let settings =
        Settings { home: home.into(), listen: ([127, 0, 0, 1], 0).into(), files: Limits::default() };
    Hub::open(settings).await.map(|_| ()).unwrap_err().to_string()
}

#[tokio::test]
async fn without_its_key_the_hub_says_so_and_can_go_on_without_the_secrets() {
    let home = hub().await;
    let new = json!({ "name": "A", "hosts": ["a.dev"], "sent_as": "bearer", "secret": PLANTED });
    let id = home.client.post("/v1/credentials", &new).await["id"].as_str().unwrap().to_owned();
    let profile = json!({ "name": "With A", "credentials": [id] });
    home.client.post("/v1/profiles", &profile).await;
    assert!(home.client.get("/v1/profiles").await.1.to_string().contains("a.dev"));
    home.hub.end().await;
    let (folder, key) = (home.folder, "hub.key");
    let kept = std::fs::read(folder.path().join(key)).unwrap();
    assert!(forget_secrets(folder.path()).await.unwrap_err().to_string().contains("nothing is lost"));
    std::fs::remove_file(folder.path().join(key)).unwrap();
    let error = refusal(folder.path()).await;
    assert!(error.contains("hub.key") && error.contains("huxflux forget-secrets"), "{error}");

    // Found again.
    std::fs::write(folder.path().join(key), kept).unwrap();
    let hub = start(folder.path().into()).await;
    let client = local_client(&hub, &folder).await;
    assert_eq!(client.get("/v1/credentials").await.1[0]["needs_secret"], false);
    assert!(forget_secrets(folder.path()).await.unwrap_err().to_string().contains("another hub"));
    hub.end().await;

    std::fs::remove_file(folder.path().join(key)).unwrap();
    forget_secrets(folder.path()).await.unwrap();
    let hub = start(folder.path().into()).await;
    let client = local_client(&hub, &folder).await;
    let known = client.get("/v1/credentials").await.1;
    assert_eq!((&known[0]["id"], &known[0]["needs_secret"]), (&json!(id), &json!(true)));
    assert!(!client.get("/v1/profiles").await.1.to_string().contains("a.dev"), "nobody can use it");
    let (status, _) = client.send(Method::PUT, &format!("/v1/credentials/{id}"), &new).await;
    assert_eq!(status, 204);
    assert_eq!(client.get("/v1/credentials").await.1[0]["needs_secret"], false);
    let (status, _) = client.send(Method::GET, "/v1/health", &Value::Null).await;
    assert_eq!(status, 200);
    hub.end().await;
    let nowhere = TempDir::new().unwrap();
    assert!(forget_secrets(nowhere.path()).await.unwrap_err().to_string().contains("there is no hub"));
}

/// No pattern knows them, and the process that saved the report didn't either.
#[tokio::test]
async fn no_report_about_a_crash_has_a_secret_that_the_hub_knows() {
    let folder = TempDir::new().unwrap();
    plant(&folder.path().join("hub.db"));
    let log: Vec<_> = SAVED.iter().map(|(name, _)| format!("the {name} is {PLANTED}-{name}.")).collect();
    let crash = |id: huxflux_kernel::CrashId| {
        json!({
            "id": id, "part": "hub", "plugin": null, "computer": "desk", "at_ms": jiff::Timestamp::now().as_millisecond(),
            "version": "1", "system": "Linux", "ended": { "code": 1, "signal": null, "text": "ended" },
            "panic": { "message": format!("{PLANTED}-token"), "place": "a" }, "lately": 1, "log": log,
        })
    };
    let id = huxflux_kernel::CrashId::generate();
    let crashes = folder.path().join("crashes");
    std::fs::create_dir(&crashes).unwrap();
    let file = crashes.join(format!("{id}.json"));
    std::fs::write(&file, crash(id).to_string()).unwrap();
    let hub = start(folder.path().into()).await;
    let client = local_client(&hub, &folder).await;
    let path = format!("/v1/crashes/{id}");
    let find = async {
        while client.send(Method::GET, &path, &Value::Null).await.0 != 200 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(SOON, find).await.expect("the hub should collect it");
    let report = client.get(&path).await.1;
    let lines: Vec<_> = report["log"].as_array().unwrap().iter().map(|line| line.as_str().unwrap()).collect();
    let expected: Vec<_> = SAVED.iter().map(|(name, _)| format!("the {name} is [removed].")).collect();
    assert_eq!(lines, expected);
    assert!(!report.to_string().contains(PLANTED));
    assert!(!std::fs::read_to_string(file).unwrap().contains(PLANTED));
    hub.end().await;
}
