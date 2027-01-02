//! Signing in to a relay that asks who somebody is, for hubs and apps. It opens the relay, and never a hub.

use std::{fmt, sync::Arc, time::Duration};

use futures_util::StreamExt;
use huxflux_kernel::{Error, ErrorKind, Result, is_protected};
use reqwest::{Client, RequestBuilder, StatusCode, header::CONTENT_TYPE};
use serde::{Deserialize, de::DeserializeOwned};
use tokio::{
    sync::Mutex,
    time::{Instant, sleep, timeout_at},
};
use url::{Url, form_urlencoded};

use crate::tunnel_socket::offline;

const PATIENCE: Duration = Duration::from_secs(10);
/// A relay is not trusted, so it can't make us keep more than this.
const LARGEST: usize = 256 * 1024;
/// Renewed this long before the relay stops taking it.
const EARLY: Duration = Duration::from_mins(1);
const LONGEST_WAIT: u64 = 30 * 60;
const DEVICE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// A sign-in that has started. The user opens `address` in any browser, checks that it shows `code`, and signs in there.
pub struct SignIn {
    pub address: Url,
    pub code: String,
    pub ends: Instant,
    http: Client,
    relay: Url,
    device_code: String,
    interval: Duration,
}

/// Save `refresh`, but only where other secrets of this device are.
#[derive(Clone, PartialEq, Eq)]
pub struct SignedIn {
    pub refresh: String,
    /// The email address with which the user signed in.
    pub account: String,
}

/// Never shows the token, so it can't reach a log.
impl fmt::Debug for SignedIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SignedIn({})", self.account)
    }
}

/// One of the user's hubs that is connected to the relay. The relay could lie about all of it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ConnectedHub {
    pub hub: String,
    pub name: String,
    pub version: String,
}

/// A device that is signed in. Gets a new access token by itself when it needs one.
#[derive(Clone)]
pub struct Session(Arc<Inner>);

struct Inner {
    http: Client,
    relay: Url,
    refresh: String,
    access: Mutex<Option<(String, Instant)>>,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Session({})", self.0.relay)
    }
}

#[derive(Deserialize)]
struct Started {
    device_code: String,
    user_code: String,
    verification_uri_complete: Url,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    #[serde(default)]
    account: String,
}

#[derive(Deserialize)]
struct Hubs {
    hubs: Vec<ConnectedHub>,
}

#[derive(Deserialize)]
struct Refused {
    error: String,
}

enum Answer<T> {
    Fine(T),
    Refused(String),
}

/// Starts to sign in to `relay`. `name` tells the user which device it is.
pub async fn sign_in(http: &Client, relay: &Url, name: &str) -> Result<SignIn> {
    let request = post(http, relay, "device", &[("client_id", "huxflux"), ("device_name", name)])?;
    let Answer::Fine(started) = ask::<Started>(request).await? else {
        return Err(offline("It has no sign-in."));
    };
    let address = started.verification_uri_complete;
    // Otherwise a relay could make this device open anything.
    if !is_protected(&address) || address.origin() != relay.origin() {
        return Err(offline("Its sign-in is at another address. Use the relay's own address."));
    }
    Ok(SignIn {
        address,
        code: started.user_code,
        ends: Instant::now() + Duration::from_secs(started.expires_in.min(LONGEST_WAIT)),
        http: http.clone(),
        relay: relay.clone(),
        device_code: started.device_code,
        interval: Duration::from_secs(started.interval.unwrap_or(5).clamp(1, 60)),
    })
}

impl SignIn {
    /// Returns once the user has signed in, or an error when it takes too long.
    pub async fn wait(&self) -> Result<SignedIn> {
        let expired = || Error::denied("sign_in_expired", "Nobody signed in for too long. Start again.");
        timeout_at(self.ends, self.ask_until_done()).await.map_err(|_| expired())?
    }

    async fn ask_until_done(&self) -> Result<SignedIn> {
        let mut interval = self.interval;
        loop {
            sleep(interval).await;
            let form = [("grant_type", DEVICE), ("device_code", &self.device_code), ("client_id", "huxflux")];
            match ask::<Tokens>(post(&self.http, &self.relay, "token", &form)?).await {
                Ok(Answer::Fine(Tokens { refresh_token: Some(refresh), account, .. })) => {
                    return Ok(SignedIn { refresh, account });
                }
                Ok(Answer::Refused(error)) if error == "authorization_pending" => {}
                Ok(Answer::Refused(error)) if error == "slow_down" => interval += Duration::from_secs(5),
                Ok(_) => {
                    return Err(Error::denied(
                        "sign_in_refused",
                        "The relay refused this sign-in. Start again.",
                    ));
                }
                // The relay may be restarting.
                Err(_) => {}
            }
        }
    }
}

impl Session {
    pub fn new(http: Client, relay: Url, refresh: String) -> Self {
        Self(Arc::new(Inner { http, relay, refresh, access: Mutex::default() }))
    }

    /// The error `signed_out` means that the user has to sign in again.
    pub async fn access(&self) -> Result<String> {
        let mut access = self.0.access.lock().await;
        if let Some((token, until)) = &*access
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let form = [("grant_type", "refresh_token"), ("refresh_token", &self.0.refresh)];
        match ask::<Tokens>(post(&self.0.http, &self.0.relay, "token", &form)?).await? {
            Answer::Fine(Tokens { access_token, expires_in, .. }) => {
                let valid = Duration::from_secs(expires_in.min(LONGEST_WAIT * 48)).saturating_sub(EARLY);
                *access = Some((access_token.clone(), Instant::now() + valid));
                Ok(access_token)
            }
            Answer::Refused(error) if error == "invalid_grant" => Err(Error::new(
                ErrorKind::Unauthenticated,
                "signed_out",
                "The sign-in at the relay has ended. Sign in again.",
            )),
            Answer::Refused(error) => Err(offline(&format!("It answered `{error}`."))),
        }
    }

    /// Another one in place of one that the relay didn't take.
    pub async fn renew(&self, refused: &str) -> Result<String> {
        self.0.access.lock().await.take_if(|(token, _)| token == refused);
        self.access().await
    }

    /// The user's hubs that are connected to the relay now.
    pub async fn hubs(&self) -> Result<Vec<ConnectedHub>> {
        let address = path(&self.0.relay, &["v1", "hubs"])?;
        let list =
            async |access: &str| ask::<Hubs>(self.0.http.get(address.clone()).bearer_auth(access)).await;
        let access = self.access().await?;
        let answer = match list(&access).await {
            Err(error) if error.kind() == ErrorKind::Unauthenticated => {
                list(&self.renew(&access).await?).await
            }
            answer => answer,
        };
        match answer? {
            Answer::Fine(answer) => Ok(answer.hubs),
            Answer::Refused(error) => Err(offline(&format!("It answered `{error}`."))),
        }
    }

    /// Signs this device out at the relay, which also ends its connections.
    pub async fn end(&self) -> Result<()> {
        let request = post(&self.0.http, &self.0.relay, "revoke", &[("token", &self.0.refresh)])?;
        let answer = request.timeout(PATIENCE).send().await.map_err(unreachable)?;
        if answer.status().is_success() { Ok(()) } else { Err(offline("It didn't sign this device out.")) }
    }
}

pub(crate) fn path(relay: &Url, parts: &[&str]) -> Result<Url> {
    let mut address = relay.clone();
    address
        .path_segments_mut()
        .map_err(|()| Error::invalid("invalid_relay", "This is not the address of a relay."))?
        .pop_if_empty()
        .extend(parts);
    Ok(address)
}

fn post(http: &Client, relay: &Url, what: &str, form: &[(&str, &str)]) -> Result<RequestBuilder> {
    let content = form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
    let request = http.post(path(relay, &["v1", "oauth", what])?);
    Ok(request.header(CONTENT_TYPE, "application/x-www-form-urlencoded").body(content))
}

fn unreachable(error: reqwest::Error) -> Error {
    offline(&error.without_url().to_string())
}

async fn ask<T: DeserializeOwned>(request: RequestBuilder) -> Result<Answer<T>> {
    let response = request.timeout(PATIENCE).send().await.map_err(unreachable)?;
    let status = response.status();
    let (mut content, mut parts) = (Vec::new(), response.bytes_stream());
    while let Some(part) = parts.next().await {
        content.extend_from_slice(&part.map_err(unreachable)?);
        if content.len() > LARGEST {
            return Err(offline("Its answer is too long."));
        }
    }
    let unclear = |_| offline("Its answer can't be read.");
    match status {
        status if status.is_success() => Ok(Answer::Fine(serde_json::from_slice(&content).map_err(unclear)?)),
        StatusCode::BAD_REQUEST => {
            let refused: Refused = serde_json::from_slice(&content).map_err(unclear)?;
            Ok(Answer::Refused(refused.error))
        }
        StatusCode::UNAUTHORIZED => Err(sign_in_required()),
        status => Err(offline(&format!("It answered {status}."))),
    }
}

pub(crate) fn sign_in_required() -> Error {
    Error::new(ErrorKind::Unauthenticated, "sign_in_required", "Sign in to this relay first.")
}
