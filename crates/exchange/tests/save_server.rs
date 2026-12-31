use reqwest::Method;
use serde_json::json;

use crate::support::{
    apps::{Answer, app, fake},
    home,
};

#[tokio::test]
async fn a_server_shows_for_whom_it_is_connected_and_never_its_token() {
    let (app, home) = (app().await, home().await);
    let id = app.connect(&home.address(), &home.token).await;
    let list = app.get("/v1/artifact-servers").await;
    assert_eq!(list["data"][0]["id"], id.as_str());
    assert_eq!(
        (&list["data"][0]["person_name"], &list["data"][0]["signed_in"]),
        (&json!("The user"), &json!(true))
    );
    assert!(!list.to_string().contains(&home.token));
    assert_eq!(app.connect(&home.address(), &home.token).await, id, "the same person again");

    let token = home.token.clone();
    let found = app.hub.read(move |connection| {
        let sql = "SELECT (SELECT count(*) FROM events WHERE data LIKE '%' || ?1 || '%')
                       + (SELECT count(*) FROM exchange_servers WHERE token = ?1)";
        Ok(connection.query_row(sql, [token], |row| row.get::<_, u32>(0))?)
    });
    assert_eq!(found.await, 0, "neither in an event nor readable in the database");
}

#[tokio::test]
async fn a_token_only_goes_to_the_server_that_the_user_entered() {
    let (app, one, other) = (app().await, fake().await, fake().await);
    let refused = async |url: &str| {
        app.refused(Method::POST, "/v1/artifact-servers", json!({ "url": url, "token": "secret" })).await
    };
    let about = json!({
        "versions": [1], "name": "One", "api": format!("{}/api", other.url), "auth": [], "features": [],
    });
    one.says("/.well-known/common-artifacts", &about);
    assert_eq!(refused(&one.url).await, "invalid_address");
    let moved = Answer { status: 307, location: format!("{}/api/me", other.url), ..Answer::default() };
    one.says(
        "/.well-known/common-artifacts",
        &json!({
            "versions": [1], "name": "One", "api": "/api", "auth": [], "features": [],
        }),
    );
    one.answers("/api/me", moved);
    assert_eq!(refused(&one.url).await, "broken_answer");
    assert!(other.seen().is_empty(), "{:?}", other.seen());

    one.answers("/api/me", Answer { status: 401, ..Answer::default() });
    assert_eq!(refused(&one.url).await, "not_signed_in");
    for private in ["http://10.0.0.7", "https://192.168.1.1", "https://169.254.169.254", "file:///etc/passwd"]
    {
        assert_eq!(refused(private).await, "invalid_address", "{private}");
    }
    assert_eq!(app.get("/v1/artifact-servers").await["data"], json!([]));
}
