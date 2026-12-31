use axum::{
    extract::Request,
    http::{HeaderMap, header::AUTHORIZATION},
    middleware::Next,
    response::{IntoResponse, Response},
};
use huxflux_access::is_artifact_key;
use huxflux_commonartifacts::WELL_KNOWN;
use huxflux_exchange::API;
use huxflux_kernel::Error;
use huxflux_web::Failed;

/// Around everything that the hub answers, so the key of another system opens no endpoint that is added later
/// either. The protocol's own address checks what the key may do.
pub(crate) async fn keep_to_artifacts(request: Request, next: Next) -> Response {
    if !has_artifact_key(request.headers()) || is_for_artifacts(request.uri().path()) {
        return next.run(request).await;
    }
    let text = format!("This key only opens the artifacts of this hub, at {API}.");
    Failed(Error::denied("only_artifacts", text)).into_response()
}

/// In whatever way it is written, because this must not be less strict than an endpoint.
fn has_artifact_key(headers: &HeaderMap) -> bool {
    let sent = headers.get_all(AUTHORIZATION).iter().filter_map(|value| value.to_str().ok());
    sent.flat_map(str::split_whitespace).any(is_artifact_key)
}

fn is_for_artifacts(path: &str) -> bool {
    path == WELL_KNOWN || path.strip_prefix(API).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_protocol_has_an_address_for_it() {
        for (path, expected) in [
            ("/common-artifacts/v1", true),
            ("/common-artifacts/v1/artifacts", true),
            ("/.well-known/common-artifacts", true),
            ("/common-artifacts/v10/artifacts", false),
            ("/common-artifacts", false),
            ("/v1/artifacts", false),
            ("//common-artifacts/v1/me", false),
            ("/", false),
        ] {
            assert_eq!(is_for_artifacts(path), expected, "{path}");
        }
    }

    #[test]
    fn it_is_known_however_it_is_sent() {
        for (sent, expected) in [
            (vec!["Bearer huxflux_artifacts_a"], true),
            (vec!["bearer  huxflux_artifacts_a"], true),
            (vec!["Bearer huxflux_client_a", "Bearer huxflux_artifacts_a"], true),
            (vec!["Bearer huxflux_client_a"], false),
            (vec![], false),
        ] {
            let headers = sent.iter().map(|sent| (AUTHORIZATION, sent.parse().unwrap()));
            assert_eq!(has_artifact_key(&headers.collect()), expected, "{sent:?}");
        }
    }
}
