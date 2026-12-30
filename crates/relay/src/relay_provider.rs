//! Asks a standard identity provider who somebody is, with `OpenID` Connect.

use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use futures_util::StreamExt;
use huxflux_kernel::{Error, ErrorKind, Result, hash_secret, is_protected};
use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};
use tokio::{sync::Mutex, time::Instant};
use url::{Url, form_urlencoded};

use crate::{relay_store::Person, relay_users::clean_email};

const PATIENCE: Duration = Duration::from_secs(10);
/// Its addresses rarely change.
const DESCRIPTION_FOR: Duration = Duration::from_hours(1);
const LARGEST_ANSWER: usize = 256 * 1024;
/// Clocks may differ by this much.
const LEEWAY_MS: i64 = 60_000;
/// It verifies addresses once, and answers for a domain only if it also manages the domain's accounts.
/// <https://developers.google.com/identity/gsi/web/guides/verify-google-id-token>
const NOT_FOR_DOMAINS: &str = "https://accounts.google.com";
const ITS_OWN_DOMAIN: &str = "gmail.com";

pub(crate) struct Provider {
    issuer: String,
    client_id: String,
    client_secret: String,
    http: Client,
    description: Mutex<Option<(Instant, Description)>>,
}

/// What it says about itself.
#[derive(Clone, Deserialize)]
struct Description {
    issuer: String,
    authorization_endpoint: Url,
    token_endpoint: Url,
    #[serde(default)]
    token_endpoint_auth_methods_supported: Vec<String>,
}

#[derive(Deserialize)]
struct Answer {
    id_token: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    azp: Option<String>,
    sub: String,
    exp: i64,
    nonce: Option<String>,
    email: Option<String>,
    #[serde(default)]
    email_verified: bool,
    /// The organisation that manages the account.
    hd: Option<String>,
}

fn unavailable(why: &str) -> Error {
    tracing::warn!("the identity provider can't be used: {why}");
    Error::new(ErrorKind::Internal, "provider_unavailable", "The sign-in service doesn't answer. Try again.")
}

fn refused(why: &str) -> Error {
    tracing::warn!("a sign-in was refused: {why}");
    Error::denied("sign_in_refused", "This sign-in is not valid. Start again.")
}

impl Provider {
    pub(crate) fn new(issuer: String, client_id: String, client_secret: String) -> anyhow::Result<Self> {
        let address: Url = issuer.parse()?;
        anyhow::ensure!(is_protected(&address), "the address of the identity provider must start with https");
        let http = Client::builder().redirect(Policy::none()).timeout(PATIENCE);
        let http = if huxflux_kernel::is_this_computer(&address) { http.no_proxy() } else { http }.build()?;
        Ok(Self { issuer, client_id, client_secret, http, description: Mutex::default() })
    }

    async fn describe(&self) -> Result<Description> {
        let mut known = self.description.lock().await;
        if let Some((at, description)) = &*known
            && at.elapsed() < DESCRIPTION_FOR
        {
            return Ok(description.clone());
        }
        let address = format!("{}/.well-known/openid-configuration", self.issuer.trim_end_matches('/'));
        let description: Description = read(self.http.get(address)).await?;
        if description.issuer != self.issuer {
            return Err(unavailable("it says that it is another one"));
        }
        if !is_protected(&description.authorization_endpoint) || !is_protected(&description.token_endpoint) {
            return Err(unavailable("one of its addresses has no https"));
        }
        *known = Some((Instant::now(), description.clone()));
        Ok(description)
    }

    /// Where the person signs in. `verifier` stays secret until `person`.
    pub(crate) async fn address(&self, back: &Url, state: &str, nonce: &str, verifier: &str) -> Result<Url> {
        let mut address = self.describe().await?.authorization_endpoint;
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
        address.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", &self.client_id),
            ("redirect_uri", back.as_str()),
            ("scope", "openid email"),
            ("state", state),
            ("nonce", nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            // Never goes on silently with whoever is signed in.
            ("prompt", "select_account"),
        ]);
        Ok(address)
    }

    /// Exchanges the code that the person's browser brought.
    pub(crate) async fn person(
        &self,
        code: &str,
        back: &Url,
        nonce: &str,
        verifier: &str,
        now_ms: i64,
    ) -> Result<Person> {
        let description = self.describe().await?;
        let in_form =
            description.token_endpoint_auth_methods_supported.iter().any(|way| way == "client_secret_post");
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", back.as_str()),
            ("code_verifier", verifier),
        ];
        let mut request = self.http.post(description.token_endpoint);
        if in_form {
            form.extend([("client_id", self.client_id.as_str()), ("client_secret", &self.client_secret)]);
        } else {
            let encoded = |text: &str| form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();
            request = request.basic_auth(encoded(&self.client_id), Some(encoded(&self.client_secret)));
        }
        let content = form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
        let request = request
            .header("content-type", "application/x-www-form-urlencoded")
            .header("accept", "application/json")
            .body(content);
        let answer: Answer = read(request).await?;
        self.check(&answer.id_token, nonce, now_ms)
    }

    /// The token comes straight from the provider over HTTPS. The standard then allows this in place of
    /// checking its signature: <https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation>.
    fn check(&self, token: &str, nonce: &str, now_ms: i64) -> Result<Person> {
        let content = token.split('.').nth(1).and_then(|content| BASE64_URL_SAFE_NO_PAD.decode(content).ok());
        let claims: Option<Claims> = content.and_then(|content| serde_json::from_slice(&content).ok());
        let claims = claims.ok_or_else(|| refused("the token can't be read"))?;
        let for_us = match &claims.aud {
            Audience::One(audience) => *audience == self.client_id,
            Audience::Many(audiences) => *audiences == [self.client_id.as_str()],
        };
        let for_us = for_us && claims.azp.as_ref().is_none_or(|party| *party == self.client_id);
        for (fine, why) in [
            (claims.iss == self.issuer, "it is from another provider"),
            (for_us, "it is for someone else"),
            (claims.exp.saturating_mul(1000).saturating_add(LEEWAY_MS) > now_ms, "it is too old"),
            (claims.nonce.as_deref() == Some(nonce), "it belongs to another sign-in"),
            (!claims.sub.is_empty(), "it has no person"),
        ] {
            if !fine {
                return Err(refused(why));
            }
        }
        let email = claims.email.filter(|_| claims.email_verified).and_then(|email| clean_email(&email));
        let email = email.ok_or_else(|| {
            Error::denied(
                "email_not_verified",
                "This account has no verified email address. Use another one.",
            )
        })?;
        let domain = email.split_once('@').map(|(_, domain)| domain);
        let vouched = self.issuer != NOT_FOR_DOMAINS
            || domain == Some(ITS_OWN_DOMAIN)
            || claims.hd.is_some_and(|managed| Some(managed.to_lowercase().as_str()) == domain);
        Ok(Person { owner: hash_secret(&format!("{}\n{}", self.issuer, claims.sub)), email, vouched })
    }
}

async fn read<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    let response = request.send().await.map_err(|error| unavailable(&error.without_url().to_string()))?;
    let status = response.status();
    if status.is_client_error() {
        return Err(refused(&format!("the provider answered {status}")));
    }
    if !status.is_success() {
        return Err(unavailable(&format!("it answered {status}")));
    }
    let (mut content, mut parts) = (Vec::new(), response.bytes_stream());
    while let Some(part) = parts.next().await {
        content.extend_from_slice(&part.map_err(|error| unavailable(&error.without_url().to_string()))?);
        if content.len() > LARGEST_ANSWER {
            return Err(unavailable("its answer is too long"));
        }
    }
    serde_json::from_slice(&content).map_err(|_| unavailable("its answer can't be read"))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn provider(issuer: &str) -> Provider {
        Provider::new(issuer.into(), "relay".into(), "secret".into()).unwrap()
    }

    fn token(issuer: &str, changes: &Value) -> String {
        let mut claims = json!({
            "iss": issuer, "aud": "relay", "sub": "1", "exp": 100, "nonce": "n",
            "email": "alice@example.com", "email_verified": true,
        });
        for (name, value) in changes.as_object().unwrap() {
            claims[name] = value.clone();
        }
        format!("e30.{}.", BASE64_URL_SAFE_NO_PAD.encode(claims.to_string()))
    }

    #[test]
    fn only_a_fresh_token_for_this_sign_in_and_this_relay_counts() {
        let issuer = "https://id.example";
        let check = |changes: Value| provider(issuer).check(&token(issuer, &changes), "n", 50_000);
        let alice = check(json!({})).unwrap();
        assert_eq!((alice.email.as_str(), alice.vouched), ("alice@example.com", true));
        assert_eq!(check(json!({ "aud": ["relay"], "azp": "relay" })).unwrap(), alice);
        assert_eq!(check(json!({ "email": "new@example.com" })).unwrap().owner, alice.owner);
        assert_ne!(check(json!({ "sub": "2" })).unwrap().owner, alice.owner);
        for wrong in [
            json!({ "iss": "https://id.example/" }),
            json!({ "iss": "https://evil.example" }),
            json!({ "aud": "other" }),
            json!({ "aud": ["other", "relay"] }),
            json!({ "aud": [] }),
            json!({ "azp": "other" }),
            json!({ "exp": -10 }),
            json!({ "nonce": "other" }),
            json!({ "nonce": null }),
            json!({ "sub": "" }),
        ] {
            assert_eq!(check(wrong.clone()).unwrap_err().code(), "sign_in_refused", "{wrong}");
        }
        for wrong in [json!({ "email_verified": false }), json!({ "email": null }), json!({ "email": "x" })] {
            assert_eq!(check(wrong.clone()).unwrap_err().code(), "email_not_verified", "{wrong}");
        }
        for wrong in ["", "a.b", "a.!.c"] {
            assert!(provider(issuer).check(wrong, "n", 0).is_err());
        }
    }

    #[test]
    fn google_answers_only_for_domains_that_it_manages() {
        let google = provider(NOT_FOR_DOMAINS);
        for (changes, vouched) in [
            (json!({}), false),
            (json!({ "hd": "other.example" }), false),
            (json!({ "hd": "example.com" }), true),
            (json!({ "email": "alice@gmail.com" }), true),
        ] {
            let person = google.check(&token(NOT_FOR_DOMAINS, &changes), "n", 0).unwrap();
            assert_eq!(person.vouched, vouched, "{changes}");
        }
    }
}
