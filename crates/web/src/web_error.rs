use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use huxflux_kernel::{Error, ErrorKind};
use serde::Serialize;
use utoipa::ToSchema;

/// Every error has this form.
#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct Problem {
    pub error: ProblemDetails,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct ProblemDetails {
    /// Stable, so clients may act on it.
    pub code: String,
    /// For people.
    pub message: String,
}

/// An error as an HTTP response. The cause of an internal error is logged and never sent.
#[derive(Debug)]
pub struct Failed(pub Error);

impl From<Error> for Failed {
    fn from(error: Error) -> Self {
        Self(error)
    }
}

impl IntoResponse for Failed {
    fn into_response(self) -> Response {
        let Self(error) = self;
        let status = match error.kind() {
            ErrorKind::Invalid => StatusCode::BAD_REQUEST,
            ErrorKind::Unauthenticated => StatusCode::UNAUTHORIZED,
            ErrorKind::Denied => StatusCode::FORBIDDEN,
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Conflict => StatusCode::CONFLICT,
            ErrorKind::Limited => StatusCode::TOO_MANY_REQUESTS,
            ErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        if error.kind() == ErrorKind::Internal {
            tracing::error!("a request failed: {error}");
        }
        let details = ProblemDetails { code: error.code().into(), message: error.message().into() };
        (status, Json(Problem { error: details })).into_response()
    }
}
