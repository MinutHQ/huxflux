use axum::{
    body::{Body, HttpBody},
    extract::{Request, State},
    http::HeaderMap,
    middleware::Next,
    response::Response,
};
use futures_util::{StreamExt, stream::unfold};
use huxflux_access::{
    artifact_key, authenticate_client, bearer, is_artifact_key, until_key_removed, use_artifact_key,
};
use huxflux_artifacts::Visitor;
use huxflux_commonartifacts::{AGENT_HEADER, Agent, Audience, Code, Refusal};
use huxflux_kernel::ArtifactKeyId;
use huxflux_web::Web;
use percent_encoding::percent_decode_str;

use crate::exchange_refused::{Answer, Refused};

const LONGEST_NAME: usize = 100;

/// Who asks over the protocol.
#[derive(Clone, Debug)]
pub(crate) struct Asking {
    pub(crate) visitor: Visitor,
}

/// Around the whole API: nobody hears anything without a valid token, not even that something doesn't exist.
pub(crate) async fn sign_in(State(web): State<Web>, request: Request, next: Next) -> Answer<Response> {
    let token = bearer(request.headers())?.to_owned();
    if !is_artifact_key(&token) {
        let client = web.store.read(move |connection| authenticate_client(connection, &token)).await?;
        return Ok(next.run(asked(request, None, &client.name)?).await);
    }
    let key = use_artifact_key(&web.store, &token).await?;
    let request = asked(request, Some(key.id), &key.name)?;
    let store = web.store.clone();
    let mut taken_back = Box::pin(async move { until_key_removed(&store, key.id).await });
    tokio::select! {
        biased;
        () = &mut taken_back => {
            // Fails with the reason if the key is gone.
            web.store.read(move |connection| artifact_key(connection, key.id)).await?;
            Err(Refused(Box::new(Refusal::new(Code::Internal, "The hub is stopping."))))
        }
        response = next.run(request) => Ok(cut_off(response, taken_back)),
    }
}

fn asked(mut request: Request, system: Option<ArtifactKeyId>, name: &str) -> Answer<Request> {
    let agent = agent(request.headers(), name)?;
    request.extensions_mut().insert(Asking { visitor: Visitor { system, agent, worker: None } });
    Ok(request)
}

/// Ends what is still being sent with an error, so that nobody takes a part of a file for all of it.
fn cut_off(response: Response, taken_back: impl Future<Output = ()> + Send + Unpin + 'static) -> Response {
    // Anything else is in memory already, and goes out at once.
    if response.body().size_hint().exact().is_some() {
        return response;
    }
    let (parts, body) = response.into_parts();
    let rest = unfold(Some((body.into_data_stream(), taken_back)), async |state| {
        let (mut body, mut taken_back) = state?;
        tokio::select! {
            biased;
            () = &mut taken_back => Some((Err(axum::Error::new("the key was taken back")), None)),
            piece = body.next() => piece.map(|piece| (piece, Some((body, taken_back)))),
        }
    });
    Response::from_parts(parts, Body::from_stream(rest))
}

/// `None` for the user. `system` is its name, as the user knows it.
fn agent(headers: &HeaderMap, system: &str) -> Answer<Option<Agent>> {
    let audience = match headers.get(Audience::HEADER) {
        Some(header) => header.to_str().ok().and_then(|header| Audience::read(Some(header))),
        None => Some(Audience::default()),
    };
    let audience =
        audience.ok_or_else(|| Refused::invalid("Common-Artifacts-For is `person` or `agent`."))?;
    if audience == Audience::Person {
        return Ok(None);
    }
    let claimed = headers.get(AGENT_HEADER).and_then(|name| name.to_str().ok()).unwrap_or_default();
    let claimed = percent_decode_str(claimed).decode_utf8_lossy();
    let plain: String = claimed.trim().chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect();
    let name = if plain.is_empty() { system.into() } else { plain };
    Ok(Some(Agent { name, system: Some(system.into()), ..Agent::default() }))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn whoever_does_not_say_for_whom_is_an_agent() {
        let read = |headers: &[(&'static str, &'static str)]| {
            let all = headers
                .iter()
                .map(|(name, value)| ((*name).parse().unwrap(), HeaderValue::from_static(value)));
            agent(&HeaderMap::from_iter(all), "Laptop").ok()
        };
        let named = |name: &str| {
            Some(Some(Agent { name: name.into(), system: Some("Laptop".into()), ..Agent::default() }))
        };
        assert_eq!(read(&[]), named("Laptop"));
        assert_eq!(read(&[(Audience::HEADER, "agent"), (AGENT_HEADER, "R%C3%A5%0Ay")]), named("Råy"));
        assert_eq!(read(&[(Audience::HEADER, "person"), (AGENT_HEADER, "Report")]), Some(None));
        assert_eq!(read(&[(Audience::HEADER, "people")]), None);
    }
}
