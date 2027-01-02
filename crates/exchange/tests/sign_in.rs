//! Signing in to another server.

use std::collections::HashMap;

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_commonartifacts::sha256;
use reqwest::Method;
use serde_json::{Value, json};
use url::{Url, form_urlencoded};

use crate::support::{
    apps::{Answer, App, Fake, app, app_with, fake},
    ok,
};

const REDIRECT: &str = "http://127.0.0.1:4242/artifact-servers";

/// A server whose users sign in at `/tenant` of the same address.
async fn signing() -> Fake {
    let fake = fake().await;
    let url = &fake.url;
    let issuer = format!("{url}/tenant");
    let protected = json!({ "resource": format!("{url}/api"), "authorization_servers": [issuer] });
    fake.says("/.well-known/oauth-protected-resource/api", &protected);
    fake.says("/.well-known/oauth-authorization-server/tenant", &about(url));
    fake.says("/token", &granted("first", 3600));
    fake
}

fn about(url: &str) -> Value {
    json!({
        "issuer": format!("{url}/tenant"), "authorization_endpoint": format!("{url}/authorize"),
        "token_endpoint": format!("{url}/token"), "revocation_endpoint": format!("{url}/revoke"),
        "code_challenge_methods_supported": ["S256"], "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    })
}

fn granted(token: &str, expires_in: i64) -> Value {
    json!({
        "access_token": token, "token_type": "Bearer", "expires_in": expires_in, "refresh_token": "again",
    })
}

type Fields = HashMap<String, String>;

fn fields(query: &str) -> Fields {
    form_urlencoded::parse(query.as_bytes()).into_owned().collect()
}

async fn start(app: &App, url: &str) -> Fields {
    let new = json!({ "url": url, "redirect_uri": REDIRECT });
    let address: Url =
        app.post("/v1/artifact-servers/sign-in", new).await["address"].as_str().unwrap().parse().unwrap();
    fields(address.query().unwrap())
}

const FINISH: &str = "/v1/artifact-servers/sign-in/finish";

fn back(fake: &Fake, asked: &Fields) -> Value {
    json!({ "address": format!("{REDIRECT}?code=c&state={}&iss={}/tenant", asked["state"], fake.url) })
}

#[tokio::test]
async fn the_user_signs_in_and_the_hub_stays_signed_in() {
    let (app, fake) = (app().await, signing().await);
    let asked = start(&app, &fake.url).await;
    assert_eq!(
        (asked["resource"].as_str(), asked["redirect_uri"].as_str()),
        (&*format!("{}/api", fake.url), REDIRECT)
    );
    // It has ended already when it arrives, so the next request renews it.
    fake.says("/token", &granted("first", 0));
    let made = app.post(FINISH, back(&fake, &asked)).await;
    let sent = fields(&fake.seen().iter().rfind(|seen| seen.path == "/token").unwrap().body);
    let digest: Vec<u8> = {
        let hex = sha256(sent["code_verifier"].as_bytes());
        hex.as_bytes()
            .chunks(2)
            .map(|digits| u8::from_str_radix(std::str::from_utf8(digits).unwrap(), 16).unwrap())
            .collect()
    };
    assert_eq!(asked["code_challenge"], BASE64_URL_SAFE_NO_PAD.encode(digest));
    let again = app.refused(Method::POST, FINISH, back(&fake, &asked)).await;
    assert_eq!(again, "sign_in_not_found", "a sign-in works once");

    fake.says("/token", &granted("second", 3600));
    fake.says("/api/spaces", &json!({ "items": [] }));
    let id = made["id"].as_str().unwrap();
    let spaces = format!("/v1/artifact-servers/{id}/spaces");
    tokio::join!(app.get(&spaces), app.get(&spaces));
    let seen = fake.seen();
    assert_eq!(seen.last().unwrap().token, "Bearer second");
    let renewals = seen.iter().filter(|seen| seen.path == "/token").count();
    assert_eq!(renewals, 2, "two at once would end the sign-in at many servers");
    assert!(seen.iter().filter(|seen| !seen.path.starts_with("/api/")).all(|seen| seen.token.is_empty()));

    ok(app.ask(Method::DELETE, &format!("/v1/artifact-servers/{id}"))).await;
    while !fake.seen().iter().any(|seen| seen.path == "/revoke" && seen.body.contains("token=again")) {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_refused_renewal_asks_the_user_and_a_broken_server_does_not() {
    let (app, fake) = (app().await, signing().await);
    let asked = start(&app, &fake.url).await;
    fake.says("/token", &granted("first", 0));
    let made = app.post(FINISH, back(&fake, &asked)).await;
    let spaces = format!("/v1/artifact-servers/{}/spaces", made["id"].as_str().unwrap());
    fake.answers("/token", Answer { status: 503, ..Answer::default() });
    assert_eq!(app.refused(Method::GET, &spaces, Value::Null).await, "unavailable");
    assert_eq!(app.get("/v1/artifact-servers").await["data"][0]["signed_in"], true);
    let ended =
        Answer { status: 400, body: json!({ "error": "invalid_grant" }).to_string(), ..Answer::default() };
    fake.answers("/token", ended);
    assert_eq!(app.refused(Method::GET, &spaces, Value::Null).await, "not_signed_in");
    assert_eq!(app.get("/v1/artifact-servers").await["data"][0]["signed_in"], false);
}

#[tokio::test]
async fn nobody_else_can_finish_or_redirect_a_sign_in() {
    let (app, fake) = (app().await, signing().await);
    let finish =
        async |address: String| app.refused(Method::POST, FINISH, json!({ "address": address })).await;
    let asked = start(&app, &fake.url).await;
    assert_eq!(finish(format!("{REDIRECT}?code=c&state=other")).await, "sign_in_not_found");
    let state = &asked["state"];
    assert_eq!(
        finish(format!("{REDIRECT}?code=c&state={state}&iss=https://evil.example")).await,
        "broken_answer"
    );
    let asked = start(&app, &fake.url).await;
    assert_eq!(
        finish(format!("{REDIRECT}?code=c&state={}", asked["state"])).await,
        "broken_answer",
        "no issuer"
    );
    let asked = start(&app, &fake.url).await;
    let declined = format!("{REDIRECT}?error=access_denied&state={}&iss={}/tenant", asked["state"], fake.url);
    assert_eq!(finish(declined).await, "sign_in_declined");
    assert!(!fake.seen().iter().any(|seen| seen.path == "/token"), "no code was sent");

    let refused = async |redirect: &str| {
        let new = json!({ "url": fake.url, "redirect_uri": redirect });
        app.refused(Method::POST, "/v1/artifact-servers/sign-in", new).await
    };
    assert_eq!(refused("https://evil.example/artifact-servers").await, "invalid_redirect");
    let place = "/.well-known/oauth-authorization-server/tenant";
    for (field, value, expected) in [
        ("issuer", json!("https://evil.example"), "broken_answer"),
        ("code_challenge_methods_supported", json!(["plain"]), "broken_answer"),
        ("client_id_metadata_document_supported", json!(false), "token_needed"),
    ] {
        let mut wrong = about(&fake.url);
        wrong[field] = value;
        fake.says(place, &wrong);
        assert_eq!(refused(REDIRECT).await, expected, "{field}");
    }
    fake.says(place, &about(&fake.url));
    let protected =
        json!({ "resource": "https://bank.example/api", "authorization_servers": ["https://a.example"] });
    fake.says("/.well-known/oauth-protected-resource/api", &protected);
    assert_eq!(refused(REDIRECT).await, "broken_answer", "a token for someone else's server");
}

#[tokio::test]
async fn without_the_page_about_this_app_the_user_hears_why() {
    let (fake, website) = (signing().await, fake().await);
    let app = app_with(&format!("{}/client.json", website.url)).await;
    let refused = async || {
        let new = json!({ "url": fake.url, "redirect_uri": REDIRECT });
        app.refused(Method::POST, "/v1/artifact-servers/sign-in", new).await
    };
    assert_eq!(refused().await, "client_page_missing");
    website.says("/client.json", &json!("The home page, as some websites answer for any address"));
    assert_eq!(refused().await, "client_page_missing");
    // Then nobody can know from here, and the other server may still find it.
    website.answers("/client.json", Answer { status: 503, ..Answer::default() });
    assert_eq!(start(&app, &fake.url).await["client_id"], "https://huxflux.dev/common-artifacts/client.json");
}
