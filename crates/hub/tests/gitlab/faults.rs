//! What GitLab says when something is wrong.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use huxflux_hostkit::Fault;
use serde_json::json;

use super::server::said;

/// `None` if it does what was asked.
pub(crate) fn faulty(fault: Fault) -> Option<Response> {
    let refused = |status, message: &str| said((status, Vec::new(), json!({ "message": message })));
    let too_many = StatusCode::TOO_MANY_REQUESTS;
    Some(match fault {
        Fault::Limited(None) => (too_many, "Retry later\n").into_response(),
        Fault::Limited(Some(s)) => {
            (too_many, [("retry-after", s.to_string())], "Retry later\n").into_response()
        }
        Fault::SignedOut => refused(401, "401 Unauthorized"),
        Fault::NotAllowed => refused(403, "403 Forbidden"),
        Fault::Broken => StatusCode::BAD_GATEWAY.into_response(),
        Fault::Page => (StatusCode::OK, "<html>Sign in</html>").into_response(),
        Fault::Lost => return None,
    })
}
