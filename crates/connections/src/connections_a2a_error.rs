use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use huxflux_kernel::{Error, ErrorKind};
use serde_json::{Value, json};

/// An error as A2A wants it. Its own errors have names that clients know.
#[derive(Debug)]
pub(crate) struct Refusal {
    status: StatusCode,
    name: &'static str,
    /// Of A2A itself, or our own code.
    reason: String,
    is_standard: bool,
    message: String,
}

impl Refusal {
    pub(crate) fn standard(reason: &'static str, message: &str) -> Self {
        let (status, name) = match reason {
            "TASK_NOT_FOUND" => (StatusCode::NOT_FOUND, "NOT_FOUND"),
            "CONTENT_TYPE_NOT_SUPPORTED" => (StatusCode::BAD_REQUEST, "INVALID_ARGUMENT"),
            _ => (StatusCode::BAD_REQUEST, "FAILED_PRECONDITION"),
        };
        Self { status, name, reason: reason.into(), is_standard: true, message: message.into() }
    }

    pub(crate) fn body(&self) -> Value {
        let domain = if self.is_standard { "a2a-protocol.org" } else { "huxflux" };
        json!({ "error": {
            "code": self.status.as_u16(), "status": self.name, "message": self.message,
            "details": [{
                "@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": self.reason, "domain": domain,
            }],
        }})
    }
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        let standard = match error.code() {
            "request_not_found" => Some("TASK_NOT_FOUND"),
            "request_ended" => Some("UNSUPPORTED_OPERATION"),
            "content_type_not_supported" => Some("CONTENT_TYPE_NOT_SUPPORTED"),
            _ => None,
        };
        if let Some(reason) = standard {
            return Self::standard(reason, error.message());
        }
        let (status, name) = match error.kind() {
            ErrorKind::Invalid => (StatusCode::BAD_REQUEST, "INVALID_ARGUMENT"),
            ErrorKind::Unauthenticated => (StatusCode::UNAUTHORIZED, "UNAUTHENTICATED"),
            ErrorKind::Denied => (StatusCode::FORBIDDEN, "PERMISSION_DENIED"),
            ErrorKind::NotFound => (StatusCode::NOT_FOUND, "NOT_FOUND"),
            ErrorKind::Conflict => (StatusCode::CONFLICT, "ABORTED"),
            ErrorKind::Limited => (StatusCode::TOO_MANY_REQUESTS, "RESOURCE_EXHAUSTED"),
            ErrorKind::Internal => {
                tracing::error!("an outside agent's request failed: {error}");
                (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL")
            }
        };
        let (reason, message) = (error.code().to_uppercase(), error.message().to_owned());
        Self { status, name, reason, is_standard: false, message }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(self.body())).into_response();
        if self.status == StatusCode::UNAUTHORIZED {
            let how = axum::http::HeaderValue::from_static("Bearer");
            response.headers_mut().insert(axum::http::header::WWW_AUTHENTICATE, how);
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_have_the_names_that_clients_know() {
        let refusal = |error: Error| Refusal::from(error).body()["error"].clone();
        let missing = refusal(Error::not_found("request_not_found", "None"));
        let reason = |body: &Value| body["details"][0]["reason"].clone();
        assert_eq!((&missing["code"], reason(&missing)), (&json!(404), json!("TASK_NOT_FOUND")));
        let ours = refusal(Error::conflict("workers_busy", "Wait"));
        assert_eq!((&ours["status"], reason(&ours)), (&json!("ABORTED"), json!("WORKERS_BUSY")));
        assert_eq!(ours["details"][0]["domain"], json!("huxflux"));
        assert_eq!(refusal(Error::invalid("x", "y"))["code"], json!(400));
    }
}
