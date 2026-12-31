use axum::{
    extract::{Request, State},
    http::HeaderMap,
    middleware::Next,
    response::Response,
};
use huxflux_access::{authenticate_client, bearer};
use huxflux_artifacts::Visitor;
use huxflux_commonartifacts::{AGENT_HEADER, Agent, Audience};
use huxflux_web::Web;
use percent_encoding::percent_decode_str;

use crate::exchange_refused::{Answer, Refused};

const LONGEST_NAME: usize = 100;

/// Who asks over the protocol, and with which client's token.
#[derive(Clone, Debug)]
pub(crate) struct Asking {
    pub(crate) visitor: Visitor,
    pub(crate) client: String,
}

/// Around the whole API: nobody hears anything without a valid token, not even that something doesn't exist.
pub(crate) async fn sign_in(State(web): State<Web>, mut request: Request, next: Next) -> Answer<Response> {
    let token = bearer(request.headers())?.to_owned();
    let client = web.store.read(move |connection| authenticate_client(connection, &token)).await?;
    let agent = agent(request.headers(), &client.name)?;
    let visitor = Visitor { system: Some(client.id), agent };
    request.extensions_mut().insert(Asking { visitor, client: client.id.to_string() });
    Ok(next.run(request).await)
}

/// `None` for the user. `system` is the name of the client, as the user knows it.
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
