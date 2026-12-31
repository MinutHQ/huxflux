use huxflux_store::{Migration, Store};
use huxflux_tasks::MIGRATIONS;
use rusqlite::Connection;

fn upgrade(path: &std::path::Path, own: &[Migration]) {
    // Closing the store closes the database.
    drop(Store::open(path, own).unwrap());
}

#[test]
fn a_task_keeps_the_address_of_its_issue() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hub.db");
    upgrade(&path, &MIGRATIONS[..6]);
    let add = |number: u32, issue: &str| {
        let sql = "INSERT INTO tasks (id, number, title, text, gates, stage, position, created_by, created_at_ms, issue)
                   VALUES ('t' || ?1, ?1, 't', 'text', '[]', 'open', ?1, 'user', 0, nullif(?2, ''))";
        Connection::open(&path).unwrap().execute(sql, (number, issue)).unwrap();
    };
    add(1, r#"{"key":"WEB-1","url":"https://acme.example/browse/WEB-1","labels":[],"wrote_text":false}"#);
    add(2, r#"{"key":"WEB-2","url":"https://acme.example/browse/WEB-2","labels":[],"wrote_text":true}"#);
    add(3, r#"{"key":"WEB-3","url":null,"labels":[],"wrote_text":false}"#);
    add(4, "");
    upgrade(&path, MIGRATIONS);
    let connection = Connection::open(&path).unwrap();
    let mut query = connection.prepare("SELECT link, text FROM tasks ORDER BY number").unwrap();
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    let rows: Vec<(Option<String>, String)> = rows.map(Result::unwrap).collect();
    let link = |id: &str| Some(format!("https://acme.example/browse/{id}"));
    assert_eq!(rows[0], (link("WEB-1"), "text".into()));
    assert_eq!(rows[1].0, link("WEB-2"));
    assert!(rows[1].1.contains("anyone may have written them:\n\ntext"), "{}", rows[1].1);
    assert_eq!(rows[2], (None, "Ticket WEB-3\n\ntext".into()));
    assert_eq!(rows[3], (None, "text".into()));
}
