use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, request::Parts},
};
use huxflux_access::{authenticate_client, bearer};
use huxflux_artifacts::Visitor;
use huxflux_commonartifacts::{AGENT_HEADER, Agent, Audience};
use huxflux_web::Web;
use percent_encoding::percent_decode_str;

use crate::exchange_refused::Refused;

const LONGEST_NAME: usize = 100;

/// Who asks over the protocol, and with which client's token.
#[derive(Clone, Debug)]
pub(crate) struct Asking {
    pub(crate) visitor: Visitor,
    pub(crate) client: String,
}

impl FromRequestParts<Web> for Asking {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, web: &Web) -> Result<Self, Refused> {
        let token = bearer(&parts.headers)?.to_owned();
        let client = web.store.read(move |connection| authenticate_client(connection, &token)).await?;
        let visitor = visitor(&parts.headers, &client.name)
            .ok_or_else(|| Refused::invalid("Common-Artifacts-For is `person` or `agent`."))?;
        Ok(Self { visitor, client: client.id.to_string() })
    }
}

/// `system` is the name of the client, as the user knows it.
fn visitor(headers: &HeaderMap, system: &str) -> Option<Visitor> {
    let audience = match headers.get(Audience::HEADER) {
        Some(header) => Audience::read(Some(header.to_str().ok()?))?,
        None => Audience::default(),
    };
    if audience == Audience::Person {
        return Some(Visitor::User);
    }
    let claimed = headers.get(AGENT_HEADER).and_then(|name| name.to_str().ok()).unwrap_or_default();
    let claimed = percent_decode_str(claimed).decode_utf8_lossy();
    let plain: String = claimed.trim().chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect();
    let name = if plain.is_empty() { system.into() } else { plain };
    Some(Visitor::Agent(Agent { name, system: Some(system.into()), ..Agent::default() }))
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
            visitor(&HeaderMap::from_iter(all), "Laptop")
        };
        let agent = |name: &str| {
            Some(Visitor::Agent(Agent {
                name: name.into(),
                system: Some("Laptop".into()),
                ..Agent::default()
            }))
        };
        assert_eq!(read(&[]), agent("Laptop"));
        assert_eq!(read(&[(Audience::HEADER, "agent"), (AGENT_HEADER, "R%C3%A5%0Ay")]), agent("Råy"));
        assert_eq!(read(&[(Audience::HEADER, "person"), (AGENT_HEADER, "Report")]), Some(Visitor::User));
        assert_eq!(read(&[(Audience::HEADER, "people")]), None);
    }
}
