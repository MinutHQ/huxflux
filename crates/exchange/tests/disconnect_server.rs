use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{apps::app, home, ok};

#[tokio::test]
async fn what_came_from_there_goes_and_what_was_made_here_stays() {
    let (app, home) = (app().await, home().await);
    let server = app.connect(&home.address(), &home.token).await;
    let theirs = app.open(&server, &home.push("theirs", Value::Null).await).await;
    let own = crate::support::own_page(&app.hub, "own").await;
    let to = json!({ "to": { "server": server, "space": "general" } });
    app.post(&format!("/v1/artifacts/{own}/home"), to).await;
    app.get(&format!("/v1/artifacts/{own}/home")).await;

    ok(app.ask(Method::DELETE, &format!("/v1/artifact-servers/{server}"))).await;
    assert_eq!(app.get("/v1/artifact-servers").await["data"], json!([]));
    let gone = app.refused(Method::GET, &format!("/v1/artifacts/{theirs}"), Value::Null).await;
    assert_eq!(gone, "artifact_not_found");
    app.get(&format!("/v1/artifacts/{own}")).await;
    let homeless = app.refused(Method::GET, &format!("/v1/artifacts/{own}/home"), Value::Null).await;
    assert_eq!(homeless, "no_home");
    let sql = "SELECT count(*) FROM exchange_servers";
    let left = app.hub.read(move |connection| Ok(connection.query_row(sql, [], |row| row.get::<_, u32>(0))?));
    assert_eq!(left.await, 0, "the token is gone too");
}
