use axum::{
    Form, Json, Router,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use huxflux_kernel::{Error, ErrorKind};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    relay_hubs::Relay,
    relay_sign_in::{ACCESS_FOR, Asked, SignIn, Signed, TO_SIGN_IN},
};

const LONGEST: usize = 16 * 1024;
const INTERVAL: u64 = 2;
const DEVICE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// Only there when people have to sign in.
pub(crate) fn routes(sign_in: SignIn) -> Router<Relay> {
    Router::new()
        .route("/v1/oauth/device", post(device))
        .route("/v1/oauth/token", post(token))
        .route("/v1/oauth/revoke", post(revoke))
        .route("/sign-in", get(ask).post(go))
        .route("/sign-in/callback", get(back))
        .layer(DefaultBodyLimit::max(LONGEST))
        .layer(axum::Extension(sign_in))
}

type On = axum::Extension<SignIn>;

#[derive(Deserialize)]
struct Device {
    /// Shown to the person, so that they know what they let in.
    #[serde(default)]
    device_name: String,
}

#[derive(Deserialize)]
struct Grant {
    #[serde(rename = "grant_type")]
    kind: String,
    #[serde(default)]
    device_code: String,
    #[serde(default)]
    refresh_token: String,
}

#[derive(Deserialize)]
struct Revoke {
    token: String,
}

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    request: String,
}

#[derive(Deserialize)]
struct Back {
    #[serde(default)]
    state: String,
    code: Option<String>,
}

fn uncached(status: StatusCode, content: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(content)).into_response()
}

fn refused(error: &str) -> Response {
    uncached(StatusCode::BAD_REQUEST, json!({ "error": error }))
}

fn broken(error: &Error) -> Response {
    tracing::error!("a sign-in failed: {error}");
    uncached(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": "server_error" }))
}

/// RFC 8628, section 3.1.
async fn device(axum::Extension(sign_in): On, Form(device): Form<Device>) -> Response {
    let started = match sign_in.start(&device.device_name) {
        Ok(started) => started,
        Err(error) => return broken(&error),
    };
    let answer = json!({
        "device_code": started.device_code, "user_code": started.code,
        "verification_uri": sign_in.address("sign-in"), "verification_uri_complete": started.address,
        "expires_in": TO_SIGN_IN.as_secs(), "interval": INTERVAL,
    });
    uncached(StatusCode::OK, answer)
}

async fn token(axum::Extension(sign_in): On, Form(grant): Form<Grant>) -> Response {
    let signed = match grant.kind.as_str() {
        DEVICE => match sign_in.ask(&grant.device_code).await {
            Ok(Asked::Pending) => return refused("authorization_pending"),
            Ok(Asked::Expired) => return refused("expired_token"),
            Ok(Asked::Signed(signed)) => Ok(Some(signed)),
            Err(error) => Err(error),
        },
        "refresh_token" => sign_in.renew(&grant.refresh_token).await,
        _ => return refused("unsupported_grant_type"),
    };
    let Signed { access, refresh, email } = match signed {
        Ok(Some(signed)) => signed,
        Ok(None) => return refused("invalid_grant"),
        Err(error) => return broken(&error),
    };
    let mut answer = json!({
        "access_token": access, "token_type": "Bearer", "expires_in": ACCESS_FOR.as_secs(), "account": email,
    });
    if let (Some(refresh), Some(answer)) = (refresh, answer.as_object_mut()) {
        answer.insert("refresh_token".into(), refresh.into());
    }
    uncached(StatusCode::OK, answer)
}

/// RFC 7009. An unknown token is fine too.
async fn revoke(
    State(relay): State<Relay>,
    axum::Extension(sign_in): On,
    Form(Revoke { token }): Form<Revoke>,
) -> Response {
    match sign_in.revoke(&token).await {
        Ok(ended) => {
            if let Some(session) = ended {
                relay.end_session(session);
            }
            StatusCode::OK.into_response()
        }
        Err(error) => broken(&error),
    }
}

/// Asks first, because someone else could have sent this link.
async fn ask(axum::Extension(sign_in): On, Query(Request { request }): Query<Request>) -> Response {
    let asked = match sign_in.request(&request) {
        Ok(asked) => asked,
        Err(error) => return problem(&error),
    };
    let content = format!(
        "<h1>Sign in {name}?</h1><p>Go on only if you just started this, and {name} shows this code:</p>\
         <p class=code>{code}</p><form method=post action=\"{action}\">\
         <input type=hidden name=request value=\"{request}\"><button>Yes, sign in</button></form>",
        name = escape(&asked.name),
        code = escape(&asked.code),
        action = escape(sign_in.address("sign-in").as_str()),
        request = escape(&request),
    );
    page(StatusCode::OK, &content)
}

async fn go(
    axum::Extension(sign_in): On,
    headers: HeaderMap,
    Form(Request { request }): Form<Request>,
) -> Response {
    // Another page could otherwise press the button, and the provider might not ask anything.
    let origin = headers.get(header::ORIGIN).and_then(|origin| origin.to_str().ok());
    if origin != Some(sign_in.origin().as_str()) {
        return problem(&Error::denied("another_page", "Open the link from your device to sign in."));
    }
    match sign_in.to_provider(&request).await {
        Ok((address, cookie)) => {
            let cookie = set_cookie(&sign_in, &cookie, TO_SIGN_IN.as_secs());
            let to = [(header::LOCATION, address.to_string()), (header::SET_COOKIE, cookie)];
            (StatusCode::SEE_OTHER, to).into_response()
        }
        Err(error) => problem(&error),
    }
}

async fn back(
    axum::Extension(sign_in): On,
    headers: HeaderMap,
    Query(Back { state, code }): Query<Back>,
) -> Response {
    let cookie = cookie(&sign_in, &headers).unwrap_or_default();
    let mut response = match sign_in.back_from_provider(cookie, &state, code.as_deref()).await {
        Ok((email, name)) => {
            let (email, name) = (escape(&email), escape(&name));
            let text = format!("<h1>Signed in</h1><p>{name} is signed in as {email}. Go back to it.</p>");
            page(StatusCode::OK, &text)
        }
        Err(error) => problem(&error),
    };
    if let Ok(gone) = HeaderValue::from_str(&set_cookie(&sign_in, "", 0)) {
        response.headers_mut().insert(header::SET_COOKIE, gone);
    }
    response
}

/// With this start, browsers accept it only from this host itself.
fn cookie_name(sign_in: &SignIn) -> &'static str {
    if sign_in.is_https() { "__Host-huxflux-sign-in" } else { "huxflux-sign-in" }
}

fn set_cookie(sign_in: &SignIn, value: &str, seconds: u64) -> String {
    let secure = if sign_in.is_https() { "; Secure" } else { "" };
    let name = cookie_name(sign_in);
    format!("{name}={value}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Lax{secure}")
}

fn cookie<'a>(sign_in: &SignIn, headers: &'a HeaderMap) -> Option<&'a str> {
    let cookies = headers.get_all(header::COOKIE).iter().filter_map(|cookies| cookies.to_str().ok());
    let mut pairs = cookies.flat_map(|cookies| cookies.split("; ")).filter_map(|pair| pair.split_once('='));
    pairs.find(|(name, _)| *name == cookie_name(sign_in)).map(|(_, value)| value)
}

fn problem(error: &Error) -> Response {
    let status = match error.kind() {
        ErrorKind::Denied => StatusCode::FORBIDDEN,
        _ => StatusCode::BAD_GATEWAY,
    };
    page(status, &format!("<h1>Not signed in</h1><p>{}</p>", escape(error.message())))
}

fn page(status: StatusCode, content: &str) -> Response {
    let text = format!(
        "<!doctype html><html lang=en><meta charset=utf-8><title>Huxflux relay</title>\
         <meta name=viewport content=\"width=device-width\"><style>:root{{color-scheme:light dark}}\
         body{{font:1.1rem system-ui;max-width:28rem;margin:15vh auto;padding:0 1rem;overflow-wrap:anywhere}}\
         .code{{font:bold 2rem monospace}}button{{font:inherit;padding:.5rem 1rem}}</style>{content}"
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // Not stricter, or browsers don't say which page pressed the button.
        (header::REFERRER_POLICY, "same-origin"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'",
        ),
    ];
    (status, headers, text).into_response()
}

fn escape(text: &str) -> String {
    text.chars().fold(String::with_capacity(text.len()), |mut safe, letter| {
        match letter {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            letter => safe.push(letter),
        }
        safe
    })
}
