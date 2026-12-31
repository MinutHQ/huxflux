use axum::{
    extract::rejection::JsonRejection,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use huxflux_commonartifacts::{Code, Obstacle, Refusal};
use huxflux_kernel::{Error, ErrorKind};

/// An error in the form of the protocol. The cause of an internal one is logged and never sent.
#[derive(Debug)]
pub(crate) struct Refused(pub(crate) Box<Refusal>);

pub(crate) type Answer<T> = Result<T, Refused>;

impl Refused {
    pub(crate) fn invalid(detail: impl Into<String>) -> Self {
        Self(Box::new(Refusal::new(Code::Invalid, detail)))
    }
}

/// What an error of the hub means in the protocol.
fn code_of(error: &Error) -> Option<Code> {
    Some(match (error.code(), error.kind()) {
        ("artifact_deleted" | "version_deleted" | "changes_forgotten", _) => Code::Gone,
        (
            "too_large" | "file_too_large" | "storage_full" | "too_many_records" | "too_many_comments"
            | "too_many_artifacts",
            _,
        ) => Code::TooLarge,
        (_, ErrorKind::Invalid) => Code::Invalid,
        (_, ErrorKind::Unauthenticated) => Code::NotSignedIn,
        (_, ErrorKind::Denied) => Code::NotAllowed,
        (_, ErrorKind::NotFound) => Code::NotFound,
        (_, ErrorKind::Conflict) => Code::Conflict,
        (_, ErrorKind::Limited) => Code::RateLimited,
        (_, ErrorKind::Internal) => return None,
    })
}

impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        if let Some(code) = code_of(&error) {
            return Self(Box::new(Refusal::new(code, error.message())));
        }
        tracing::error!("a request failed: {error}");
        Self(Box::new(Refusal::new(Code::Internal, error.message())))
    }
}

impl From<Obstacle> for Refused {
    fn from(obstacle: Obstacle) -> Self {
        let mut refusal = Refusal::new(obstacle.code(), obstacle.to_string());
        if let Obstacle::Missing(hashes) = obstacle {
            refusal.sha256 = hashes;
        }
        Self(Box::new(refusal))
    }
}

impl From<JsonRejection> for Refused {
    fn from(rejection: JsonRejection) -> Self {
        let is_large = rejection.status() == StatusCode::PAYLOAD_TOO_LARGE;
        let code = if is_large { Code::TooLarge } else { Code::Invalid };
        Self(Box::new(Refusal::new(code, rejection.body_text())))
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let Self(refusal) = self;
        let status = StatusCode::from_u16(refusal.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut response = (status, axum::Json(&refusal)).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(Refusal::MEDIA_TYPE));
        if status == StatusCode::UNAUTHORIZED {
            headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            headers.insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
        }
        response
    }
}

/// Errors that something else has made, such as for an address that can't be read, get the form of the protocol too.
pub(crate) async fn in_form(response: Response) -> Response {
    let status = response.status();
    let form = response.headers().get(header::CONTENT_TYPE);
    if !(status.is_client_error() || status.is_server_error())
        || form.is_some_and(|form| form == Refusal::MEDIA_TYPE)
    {
        return response;
    }
    let (code, detail) = match Code::read(status.as_u16(), None) {
        Some(Code::InvalidRange) => (Code::InvalidRange, "This starts behind the end of the file."),
        Some(code) => (code, "This request can't be read."),
        None if status.is_client_error() => (Code::Invalid, "This request can't be read."),
        None => (Code::Internal, "Something went wrong."),
    };
    let mut refused = Refused(Box::new(Refusal::new(code, detail))).into_response();
    if let Some(range) = response.headers().get(header::CONTENT_RANGE) {
        refused.headers_mut().insert(header::CONTENT_RANGE, range.clone());
    }
    refused
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cause_is_never_sent() {
        let Refused(refusal) = Error::internal(std::io::Error::other("/home/kim/hub.db")).into();
        assert_eq!((refusal.status, refusal.code.as_str()), (500, "internal"));
        assert!(!refusal.detail.contains("hub.db"));
    }

    #[test]
    fn what_was_deleted_is_gone_and_not_only_missing() {
        let code = |code| code_of(&Error::not_found(code, ""));
        assert_eq!(code("artifact_deleted"), Some(Code::Gone));
        assert_eq!(code("changes_forgotten"), Some(Code::Gone));
        assert_eq!(code("artifact_not_found"), Some(Code::NotFound));
        assert_eq!(code_of(&Error::conflict("too_many_records", "")), Some(Code::TooLarge));
    }
}
