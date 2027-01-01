//! Signing in to another server as in the authorization of MCP: OAuth 2.1 with PKCE, and a client that no server
//! has to know before.

use std::{sync::Arc, time::Duration};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_commonartifacts::elsewhere;
use huxflux_kernel::{Error, Token};
use reqwest::header::{ACCEPT, CONTENT_TYPE, WWW_AUTHENTICATE};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::{sync::Mutex, time::Instant};
use url::{Url, form_urlencoded};

use crate::{
    outbound_answer::{LONGEST, answer, read},
    outbound_credentials::{Credentials, Renewal},
    outbound_network::Network,
    outbound_trouble::{Outcome, Trouble},
};

/// What the hub is for another server, which depends on what it wants there.
#[derive(Clone, Copy, Debug)]
pub struct App {
    /// The address of the document that describes it.
    pub id: &'static str,
    pub scopes: &'static str,
    /// Where the user's own computer listens, on any port. The page there passes the address on to the hub.
    pub redirect_path: &'static str,
    /// What the user can do if the server doesn't know such apps.
    pub instead: &'static str,
}
/// For a server that doesn't say how long its token works.
const HOUR_S: i64 = 3600;

/// Where to sign in for a server.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Issuer {
    #[serde(rename = "issuer")]
    name: String,
    authorization_endpoint: String,
    token_endpoint: String,
    revocation_endpoint: Option<String>,
    #[serde(default)]
    code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    client_id_metadata_document_supported: bool,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

/// A sign-in that the user has started. Only in memory, and works once.
pub struct Started {
    app: App,
    pub server: Url,
    issuer: Issuer,
    resource: String,
    redirect: String,
    verifier: String,
    state: String,
}

#[derive(Deserialize)]
struct Protected {
    resource: String,
    #[serde(default)]
    authorization_servers: Vec<String>,
}

#[derive(Deserialize)]
struct Granted {
    access_token: String,
    token_type: String,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
}

async fn load<T: serde::de::DeserializeOwned>(network: &Network, address: &Url) -> Outcome<T> {
    let request = network.to(address).get(address.clone()).header(ACCEPT, "application/json");
    read(answer(request.timeout(LONGEST)).await?).await
}

/// `resource_metadata` from the header of a 401.
fn named(header: &str) -> Option<&str> {
    let (_, rest) = header.split_once("resource_metadata=")?;
    let rest = rest.trim_start();
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map(|(address, _)| address),
        None => rest.split([',', ' ']).next(),
    }
}

/// `address` with this in front of its path, as metadata has it.
fn well_known(address: &Url, name: &str) -> Url {
    let mut found = address.clone();
    let path = address.path().trim_end_matches('/');
    found.set_path(&format!("/.well-known/{name}{path}"));
    found
}

/// Finds out where to sign in. Nothing secret is sent.
async fn discover(network: &Network, app: App, server: &Url, api: &Url) -> Outcome<(Issuer, String)> {
    let me = api.join("me").map_err(|_| Trouble::Broken("its address is wrong."))?;
    let refused = network.to(&me).get(me).timeout(LONGEST).send().await.map_err(|_| Trouble::Unavailable)?;
    let header = refused.headers().get(WWW_AUTHENTICATE).and_then(|header| header.to_str().ok());
    let place = match header.and_then(named) {
        Some(address) => elsewhere(server, address)?,
        None => well_known(api, "oauth-protected-resource"),
    };
    let protected: Protected = load(network, &place).await?;
    let resource: Url = protected.resource.parse().map_err(|_| Trouble::Broken("its sign-in is wrong."))?;
    // Otherwise it could get this hub a token for someone else's server.
    let folder = format!("{}/", resource.path().trim_end_matches('/'));
    if resource.origin() != api.origin() || !api.path().starts_with(&folder) {
        return Err(Trouble::Broken("its sign-in is for another server."));
    }
    let named = protected.authorization_servers.first();
    let named = named.ok_or(Trouble::Broken("it doesn't say where to sign in."))?;
    let address = elsewhere(server, named)?;
    let mut found = Err(Trouble::Unavailable);
    for name in ["oauth-authorization-server", "openid-configuration"] {
        found = load::<Issuer>(network, &well_known(&address, name)).await;
        if found.is_ok() {
            break;
        }
    }
    let issuer = found?;
    if issuer.name != *named {
        return Err(Trouble::Broken("the place to sign in says that it is another one."));
    }
    if !issuer.code_challenge_methods_supported.iter().any(|method| method == "S256") {
        return Err(Trouble::Broken("its sign-in isn't safe enough."));
    }
    if !issuer.client_id_metadata_document_supported {
        let text = format!("This server only signs in apps that it knows. {}", app.instead);
        return Err(Error::conflict("token_needed", text).into());
    }
    Ok((issuer, protected.resource))
}

impl App {
    /// Only to the computer where the user signs in, so that nobody else gets the code.
    pub fn check_redirect(&self, redirect: &str) -> Outcome<()> {
        let wrong = || Error::invalid("invalid_redirect", "The app has to listen at http://127.0.0.1.");
        let address: Url = redirect.parse().map_err(|_| wrong())?;
        let is_here = matches!(address.host_str(), Some("127.0.0.1" | "localhost"));
        let is_plain =
            address.query().is_none() && address.fragment().is_none() && address.username().is_empty();
        if address.scheme() == "http" && is_here && is_plain && address.path() == self.redirect_path {
            return Ok(());
        }
        Err(wrong().into())
    }
}

/// Without it, the other server would show the user an error that says nothing about the reason.
async fn check_client_page(network: &Network, app: App, page: &Url) -> Outcome<()> {
    #[derive(Deserialize)]
    struct Page {
        client_id: String,
    }
    let request = network.to(page).get(page.clone()).header(ACCEPT, "application/json");
    let is_there = match request.timeout(LONGEST).send().await {
        // The other server may reach it although this hub doesn't.
        Err(_) => true,
        Ok(answer) if answer.status().is_server_error() => true,
        Ok(answer) if !answer.status().is_success() => false,
        Ok(answer) => read::<Page>(answer).await.is_ok_and(|page| page.client_id == app.id),
    };
    if is_there {
        return Ok(());
    }
    let text = format!(
        "Signing in doesn't work yet, because the page that tells other servers about this app is missing at \
         huxflux.dev. {}",
        app.instead
    );
    Err(Error::conflict("client_page_missing", text).into())
}

/// Returns the address that the user opens.
pub async fn start(
    network: &Network,
    app: App,
    server: Url,
    api: &Url,
    redirect: String,
    page: &Url,
) -> Outcome<(Started, String)> {
    app.check_redirect(&redirect)?;
    let (issuer, resource) = discover(network, app, &server, api).await?;
    check_client_page(network, app, page).await?;
    let mut address = elsewhere(&server, &issuer.authorization_endpoint)?;
    let verifier = Token::generate("verifier")?.reveal().to_owned();
    let state = Token::generate("state")?.reveal().to_owned();
    address.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", app.id),
        ("redirect_uri", redirect.as_str()),
        ("scope", app.scopes),
        ("state", state.as_str()),
        ("code_challenge", BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier)).as_str()),
        ("code_challenge_method", "S256"),
        ("resource", resource.as_str()),
    ]);
    Ok((Started { app, server, issuer, resource, redirect, verifier, state }, address.into()))
}

const SIGN_IN_LASTS: Duration = Duration::from_mins(10);
const MOST_SIGN_INS: usize = 20;

/// Those that the user has started. Only in memory, and each works once.
#[derive(Clone, Default)]
pub struct SignIns(Arc<Mutex<Vec<(Instant, Started)>>>);

impl SignIns {
    pub async fn add(&self, started: Started) {
        let mut all = self.0.lock().await;
        all.retain(|(since, _)| since.elapsed() < SIGN_IN_LASTS);
        if all.len() >= MOST_SIGN_INS {
            all.remove(0);
        }
        all.push((Instant::now(), started));
    }

    pub async fn take(&self, back: &Returned) -> Outcome<Started> {
        let mut all = self.0.lock().await;
        all.retain(|(since, _)| since.elapsed() < SIGN_IN_LASTS);
        let place = all.iter().position(|(_, started)| started.state == back.state);
        let unknown = || Error::not_found("sign_in_not_found", "This sign-in has ended. Start it again.");
        Ok(place.map(|place| all.remove(place).1).ok_or_else(unknown)?)
    }
}

/// What came back to the user's computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Returned {
    code: Option<String>,
    state: String,
    issuer: Option<String>,
}

pub fn returned(address: &str) -> Outcome<Returned> {
    let wrong = |_| Error::invalid("invalid_address", "This isn't where the sign-in ended.");
    let address: Url = address.parse().map_err(wrong)?;
    let mut found = Returned::default();
    for (name, value) in address.query_pairs() {
        match &*name {
            "code" => found.code = Some(value.into()),
            "state" => found.state = value.into(),
            "iss" => found.issuer = Some(value.into()),
            _ => {}
        }
    }
    Ok(found)
}

/// Exchanges the code for a token.
pub async fn finish(
    network: &Network,
    started: &Started,
    back: Returned,
    now_ms: i64,
) -> Outcome<Credentials> {
    let issuer = &started.issuer;
    let is_other = match &back.issuer {
        Some(named) => *named != issuer.name,
        None => issuer.authorization_response_iss_parameter_supported,
    };
    if is_other {
        return Err(Trouble::Broken("someone else has answered the sign-in."));
    }
    let declined = || Error::conflict("sign_in_declined", "The sign-in was declined or didn't finish.");
    let code = back.code.ok_or_else(declined)?;
    let fields = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", started.redirect.as_str()),
        ("client_id", started.app.id),
        ("code_verifier", started.verifier.as_str()),
        ("resource", started.resource.as_str()),
    ];
    let place = elsewhere(&started.server, &issuer.token_endpoint)?;
    let renewal = Renewal {
        refresh_token: None,
        ends_at_ms: 0,
        token_endpoint: place.into(),
        revocation_endpoint: issuer.revocation_endpoint.clone(),
    };
    grant(network, &started.server, &renewal, &fields, now_ms).await
}

async fn grant(
    network: &Network,
    server: &Url,
    before: &Renewal,
    fields: &[(&str, &str)],
    now_ms: i64,
) -> Outcome<Credentials> {
    let place = elsewhere(server, &before.token_endpoint)?;
    let granted: Granted = read(post(network, place, fields).await?).await?;
    if !granted.token_type.eq_ignore_ascii_case("bearer") || granted.access_token.is_empty() {
        return Err(Trouble::Broken("its sign-in gives something else than a token."));
    }
    let lasts_ms = granted.expires_in.unwrap_or(HOUR_S).max(0).saturating_mul(1000);
    let renewal = Renewal {
        // Some keep the same one, and don't send it again.
        refresh_token: granted.refresh_token.or_else(|| before.refresh_token.clone()),
        ends_at_ms: now_ms.saturating_add(lasts_ms),
        ..before.clone()
    };
    Ok(Credentials { token: granted.access_token, renewal: Some(renewal) })
}

async fn post(network: &Network, place: Url, fields: &[(&str, &str)]) -> Outcome<reqwest::Response> {
    let body = form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
    let request = network.to(&place).post(place).timeout(LONGEST).header(ACCEPT, "application/json");
    answer(request.header(CONTENT_TYPE, "application/x-www-form-urlencoded").body(body)).await
}

pub(crate) async fn renew(
    network: &Network,
    app: App,
    server: &Url,
    (renewal, refresh_token): (&Renewal, &str),
    now_ms: i64,
) -> Outcome<Credentials> {
    let fields = [("grant_type", "refresh_token"), ("refresh_token", refresh_token), ("client_id", app.id)];
    grant(network, server, renewal, &fields, now_ms).await
}

/// Ends the sign-in there too, if the server can do that. Otherwise it ends by itself.
pub async fn revoke(network: &Network, app: App, server: &Url, credentials: &Credentials) {
    let Some(renewal) = &credentials.renewal else { return };
    let Some(Ok(place)) = renewal.revocation_endpoint.as_ref().map(|place| elsewhere(server, place)) else {
        return;
    };
    let token = renewal.refresh_token.as_deref().unwrap_or(&credentials.token);
    if post(network, place, &[("token", token), ("client_id", app.id)]).await.is_err() {
        tracing::info!("a sign-in to another server couldn't be ended there");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_to_sign_in_is_read_from_the_header() {
        for (header, expected) in [
            (r#"Bearer resource_metadata="https://a.example/x", scope="a""#, Some("https://a.example/x")),
            ("Bearer resource_metadata=https://a.example/x, error=b", Some("https://a.example/x")),
            (r#"Bearer realm="a""#, None),
            (r#"Bearer resource_metadata="https://a"#, None),
        ] {
            assert_eq!(named(header), expected, "{header}");
        }
        let address = "https://a.example/tenant/".parse().unwrap();
        assert_eq!(well_known(&address, "x").as_str(), "https://a.example/.well-known/x/tenant");
    }

    #[test]
    fn a_code_only_comes_back_to_the_users_own_computer() {
        for (redirect, expected) in [
            ("http://127.0.0.1:1234/artifact-servers", true),
            ("http://localhost:1234/artifact-servers", true),
            ("http://127.0.0.1:1234/other", false),
            ("https://evil.example/artifact-servers", false),
            ("http://127.0.0.1.evil.example/artifact-servers", false),
            ("http://127.0.0.1@evil.example/artifact-servers", false),
            ("http://127.0.0.1:1234/artifact-servers?a=b", false),
        ] {
            let app = App { id: "", scopes: "", redirect_path: "/artifact-servers", instead: "" };
            assert_eq!(app.check_redirect(redirect).is_ok(), expected, "{redirect}");
        }
    }
}
