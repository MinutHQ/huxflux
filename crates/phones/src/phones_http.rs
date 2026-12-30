//! What phones and hubs ask. For a hub this is any Web Push service, as RFC 8030 says.

use std::{io, time::Duration};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use huxflux_kernel::{Error, ErrorKind};
use serde_json::json;
use tokio::net::TcpListener;

use crate::{
    phones_platform::Urgency,
    phones_service::{NewPhone, NotSent, Passed, Phones, Push},
};

/// What is on its way when the program stops has this long.
pub const GRACE: Duration = Duration::from_secs(8);
/// Apple and Google take 4 KB, and it gets a third longer as text.
const LARGEST: usize = 2_918;
/// The salt, the size, a key and the end. Whatever is shorter isn't encrypted.
const SMALLEST: usize = 103;
/// Other senders see only a success, and a hub sees that nothing was sent.
const SKIPPED: &str = "push-skipped";
const KEY_LENGTH_AT: usize = 20;
/// As long as Google keeps a message.
const LONGEST_S: u32 = 28 * 24 * 60 * 60;

/// Returns once `stop` is there and the last requests have an answer.
pub async fn serve(
    listener: TcpListener,
    phones: Phones,
    stop: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    axum::serve(listener, routes(phones)).with_graceful_shutdown(stop).await
}

fn routes(phones: Phones) -> Router {
    Router::new()
        .route("/health", get(async || "ok"))
        .route("/v1/phones", post(register))
        .route("/v1/push/{address}", post(push).delete(forget))
        .layer(DefaultBodyLimit::max(8 * 1024))
        .with_state(phones)
}

async fn register(State(phones): State<Phones>, Json(new): Json<NewPhone>) -> Result<Response, Refused> {
    let endpoint = phones.register(new).await?;
    Ok((StatusCode::CREATED, Json(json!({ "endpoint": endpoint }))).into_response())
}

/// Whoever knows the address may end it, such as the app when the user signs out.
async fn forget(State(phones): State<Phones>, Path(address): Path<String>) -> Result<StatusCode, Refused> {
    phones.forget(&address).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn push(
    State(phones): State<Phones>,
    Path(address): Path<String>,
    headers: HeaderMap,
    content: Bytes,
) -> Result<Response, Refused> {
    Ok(match phones.push(&address, read(&headers, content)?).await? {
        Passed::On => StatusCode::CREATED.into_response(),
        // Not an error, because senders try again after those or forget the phone.
        Passed::Skipped => {
            let message = "Not sent. The phone has had three silent messages within an hour.";
            let body = Json(json!({ "skipped": { "code": "too_many_silent", "message": message } }));
            (StatusCode::OK, [(SKIPPED, "too_many_silent")], body).into_response()
        }
    })
}

fn read(headers: &HeaderMap, content: Bytes) -> Result<Push, Refused> {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).map(str::trim);
    let wrong = |message: &str| Refused::new(StatusCode::BAD_REQUEST, "invalid_message", message);
    let authorization = header("authorization").unwrap_or_default().to_owned();
    if content.len() > LARGEST {
        return Err(Refused::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "At most 2918 bytes fit."));
    }
    let is_encrypted = header("content-encoding") == Some("aes128gcm")
        && content.len() >= SMALLEST
        && content.get(KEY_LENGTH_AT) == Some(&65);
    if !is_encrypted {
        return Err(wrong("Encrypt it as RFC 8291 says."));
    }
    let keep_s: u32 =
        header("ttl").and_then(|ttl| ttl.parse().ok()).ok_or_else(|| wrong("TTL is missing."))?;
    let urgency = match header("urgency").unwrap_or("normal") {
        "high" => Urgency::High,
        "normal" => Urgency::Normal,
        "low" | "very-low" => Urgency::Silent,
        _ => return Err(wrong("The urgency is wrong.")),
    };
    let is_name = |text: &&str| {
        !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    };
    let topic = header("topic");
    if topic.is_some_and(|topic| topic.len() > 32 || !is_name(&topic)) {
        return Err(wrong("The topic is wrong."));
    }
    Ok(Push {
        authorization,
        urgency,
        keep_s: keep_s.min(LONGEST_S),
        topic: topic.map(Into::into),
        repeat: header("idempotency-key").filter(|key| key.len() <= 100 && is_name(key)).map(Into::into),
        content: content.into(),
    })
}

struct Refused {
    status: StatusCode,
    code: &'static str,
    message: String,
    after_s: Option<u64>,
}

impl Refused {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into(), after_s: None }
    }
}

impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        let status = match error.kind() {
            ErrorKind::Invalid => StatusCode::BAD_REQUEST,
            ErrorKind::Limited => StatusCode::TOO_MANY_REQUESTS,
            _ => {
                tracing::error!("a request failed: {error}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        Self::new(status, error.code(), error.message())
    }
}

impl From<NotSent> for Refused {
    fn from(not_sent: NotSent) -> Self {
        match not_sent {
            NotSent::Unknown => Self::new(StatusCode::NOT_FOUND, "not_found", "There is no such address."),
            NotSent::NotFromHub => {
                let message = "Only the hub that the phone named may send here, signed as RFC 8292 says.";
                Self::new(StatusCode::FORBIDDEN, "wrong_hub", message)
            }
            NotSent::Gone(reason) => Self::new(StatusCode::GONE, "gone", reason),
            NotSent::Later { reason, after_s } => Self {
                after_s: Some(after_s),
                ..Self::new(StatusCode::TOO_MANY_REQUESTS, "try_later", reason)
            },
            NotSent::Refused(reason) => Self::new(StatusCode::BAD_REQUEST, "refused", reason),
            NotSent::Broken(error) => error.into(),
        }
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let error = json!({ "code": self.code, "message": self.message });
        let mut response = (self.status, Json(json!({ "error": error }))).into_response();
        if let Some(after_s) = self.after_s {
            let name: HeaderName = header::RETRY_AFTER;
            response.headers_mut().insert(name, HeaderValue::from(after_s));
        }
        response
    }
}
