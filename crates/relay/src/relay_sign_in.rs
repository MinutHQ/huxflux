//! Who may use the relay, and how a device signs in: as RFC 8628 says, with the person's browser.

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::ensure;
use huxflux_kernel::{Error, Result, Token, hash_secret, is_protected, random};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    relay_clock::{Clock, in_ms},
    relay_provider::Provider,
    relay_store::{Session, Store},
    relay_tokens::{Purpose, Tokens},
    relay_users::Users,
};

pub(crate) const TO_SIGN_IN: Duration = Duration::from_mins(10);
pub(crate) const ACCESS_FOR: Duration = Duration::from_hours(1);
const UNUSED_FOR: Duration = Duration::from_hours(90 * 24);
const LONGEST_NAME: usize = 100;
/// Without letters that make words or look alike, as RFC 8628 suggests.
const LETTERS: [char; 16] = ['B', 'C', 'D', 'F', 'G', 'H', 'J', 'K', 'L', 'M', 'N', 'P', 'R', 'S', 'T', 'W'];

/// What the person who hosts the relay chose.
#[derive(Clone)]
pub struct SignInSettings {
    /// Where people and hubs reach the relay.
    pub url: Url,
    /// The identity provider, exactly as it names itself.
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub users: Users,
    pub file: PathBuf,
    pub clock: Clock,
}

pub struct SignIn(Arc<Inner>);

impl Clone for SignIn {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

struct Inner {
    url: Url,
    users: Users,
    provider: Provider,
    store: Store,
    tokens: Tokens,
    clock: Clock,
}

/// What a device that wants to sign in gets.
pub(crate) struct Started {
    pub(crate) device_code: String,
    pub(crate) code: String,
    pub(crate) address: Url,
}

/// In the address that the person opens.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Request {
    id: String,
    /// The device shows it too.
    pub(crate) code: String,
    pub(crate) name: String,
}

/// Ties what comes back from the provider to the browser that went there.
#[derive(Serialize, Deserialize)]
struct Browser {
    request: Request,
    state: String,
    nonce: String,
    verifier: String,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Access {
    session: i64,
}

pub(crate) struct Signed {
    pub(crate) access: String,
    /// Only the first time.
    pub(crate) refresh: Option<String>,
    pub(crate) email: String,
}

pub(crate) enum Asked {
    Signed(Signed),
    Pending,
    Expired,
}

fn expired() -> Error {
    Error::denied("sign_in_expired", "This link is too old or was already used. Start again on your device.")
}

impl SignIn {
    pub async fn open(settings: SignInSettings) -> anyhow::Result<Self> {
        let SignInSettings { url, issuer, client_id, client_secret, users, file, clock } = settings;
        ensure!(is_protected(&url), "the relay's own address must start with https");
        ensure!(url.query().is_none() && url.fragment().is_none(), "the relay's own address is only a place");
        ensure!(!client_id.is_empty() && !client_secret.is_empty(), "the client ID or secret is empty");
        let provider = Provider::new(issuer, client_id, client_secret)?;
        let (store, secret) = Store::open(&file).await?;
        let tokens = Tokens::new(&secret);
        Ok(Self(Arc::new(Inner { url, users, provider, store, tokens, clock })))
    }

    /// Ends everything of this person, also while a relay is running with the same file.
    pub async fn sign_out(file: &std::path::Path, email: &str) -> anyhow::Result<usize> {
        ensure!(file.is_file(), "{} doesn't exist", file.display());
        let (store, _) = Store::open(file).await?;
        store.end_sessions_of(email.to_lowercase()).await.map_err(|error| anyhow::anyhow!("{error}"))
    }

    pub(crate) fn is_https(&self) -> bool {
        self.0.url.scheme() == "https"
    }

    pub(crate) fn origin(&self) -> String {
        self.0.url.origin().ascii_serialization()
    }

    pub(crate) fn address(&self, path: &str) -> Url {
        let mut url = self.0.url.clone();
        // Can't fail, because an address with https has a path.
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.pop_if_empty().extend(path.split('/'));
        }
        url
    }

    fn in_time(&self, time: Duration) -> i64 {
        self.0.clock.now_ms().saturating_add(in_ms(time))
    }

    /// Remembers nothing, so starting many of them costs the relay nothing.
    pub(crate) fn start(&self, name: &str) -> Result<Started> {
        let ends = self.in_time(TO_SIGN_IN);
        let device = Token::generate("device")?;
        let device_code = self.0.tokens.sign(Purpose::Device, device.reveal(), ends)?;
        let mut code: String =
            random::<8>()?.iter().filter_map(|byte| LETTERS.get(usize::from(byte % 16))).collect();
        code.insert(4, '-');
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect();
        let name = if name.is_empty() { "a device".into() } else { name };
        let request = Request { id: hash_secret(&device_code), code: code.clone(), name };
        let mut address = self.address("sign-in");
        address
            .query_pairs_mut()
            .append_pair("request", &self.0.tokens.sign(Purpose::Request, &request, ends)?);
        Ok(Started { device_code, code, address })
    }

    pub(crate) fn request(&self, request: &str) -> Result<Request> {
        self.0.tokens.read(Purpose::Request, request, self.0.clock.now_ms()).ok_or_else(expired)
    }

    /// Where the browser goes, and what it has to bring back.
    pub(crate) async fn to_provider(&self, request: &str) -> Result<(Url, String)> {
        let request = self.request(request)?;
        let secret = || Ok::<_, Error>(Token::generate("sign_in")?.reveal().to_owned());
        let browser = Browser { request, state: secret()?, nonce: secret()?, verifier: secret()? };
        let Browser { state, nonce, verifier, .. } = &browser;
        let address = self.0.provider.address(&self.back(), state, nonce, verifier).await?;
        let cookie = self.0.tokens.sign(Purpose::Browser, &browser, self.in_time(TO_SIGN_IN))?;
        Ok((address, cookie))
    }

    fn back(&self) -> Url {
        self.address("sign-in/callback")
    }

    /// Returns the person's address and the name of the device that is signed in now.
    pub(crate) async fn back_from_provider(
        &self,
        cookie: &str,
        state: &str,
        code: Option<&str>,
    ) -> Result<(String, String)> {
        let now = self.0.clock.now_ms();
        let browser: Option<Browser> = self.0.tokens.read(Purpose::Browser, cookie, now);
        let Browser { request, nonce, verifier, .. } =
            browser.filter(|browser| browser.state == state).ok_or_else(expired)?;
        let cancelled = || {
            Error::denied("sign_in_cancelled", "You didn't sign in. Open the link again to try once more.")
        };
        let code = code.ok_or_else(cancelled)?;
        let person = self.0.provider.person(code, &self.back(), &nonce, &verifier, now).await?;
        if !self.0.users.allow(&person) {
            let message =
                format!("{} may not use this relay. Open the link again with another account.", person.email);
            return Err(Error::denied("not_allowed", message));
        }
        let Request { id, name, .. } = request;
        let email = person.email.clone();
        let first = self.0.store.signed_in(id, person, name.clone(), self.in_time(TO_SIGN_IN)).await?;
        if first { Ok((email, name)) } else { Err(expired()) }
    }

    pub(crate) async fn ask(&self, device_code: &str) -> Result<Asked> {
        let now = self.0.clock.now_ms();
        if self.0.tokens.read::<String>(Purpose::Device, device_code, now).is_none() {
            return Ok(Asked::Expired);
        }
        let refresh = Token::generate("relay")?;
        let session = self.0.store.start_session(hash_secret(device_code), refresh.hash(), now).await?;
        let Some(session) = session else { return Ok(Asked::Pending) };
        Ok(Asked::Signed(self.signed(session, Some(refresh))?))
    }

    /// `None` if the device has to sign in again.
    pub(crate) async fn renew(&self, refresh: &str) -> Result<Option<Signed>> {
        let session = self.0.store.use_session(hash_secret(refresh), self.0.clock.now_ms()).await?;
        let session = session.filter(|session| self.0.users.allow(&session.person));
        session.map(|session| self.signed(session, None)).transpose()
    }

    fn signed(&self, session: Session, refresh: Option<Token>) -> Result<Signed> {
        let content = Access { session: session.id };
        let access = self.0.tokens.sign(Purpose::Access, content, self.in_time(ACCESS_FOR))?;
        let refresh = refresh.map(|token| token.reveal().to_owned());
        Ok(Signed { access, refresh, email: session.person.email })
    }

    /// Returns the session that ended.
    pub(crate) async fn revoke(&self, refresh: &str) -> Result<Option<i64>> {
        self.0.store.end_session(hash_secret(refresh)).await
    }

    /// The database is asked each time, so an access token ends together with its session.
    pub(crate) async fn session(&self, access: &str) -> Result<Option<Session>> {
        let access: Option<Access> = self.0.tokens.read(Purpose::Access, access, self.0.clock.now_ms());
        let Some(Access { session }) = access else { return Ok(None) };
        let session = self.0.store.session(session).await?;
        Ok(session.filter(|session| self.0.users.allow(&session.person)))
    }

    pub(crate) async fn tidy(&self, open: Vec<i64>) -> Result<Vec<i64>> {
        let now = self.0.clock.now_ms();
        self.0.store.tidy(open, now, now.saturating_sub(in_ms(UNUSED_FOR))).await
    }
}
