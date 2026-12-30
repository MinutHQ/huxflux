use std::{io, path::PathBuf, sync::Arc, time::Duration};

use anyhow::ensure;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_kernel::{Clock, Error, ErrorKind, Result, is_protected};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use url::Url;

use crate::{
    phones_apps::Apps,
    phones_limits::{Counted, Counters, Limits},
    phones_platform::{AppId, Message, Platform, Refusal, Urgency},
    phones_repeats::{Repeats, Seen},
    phones_seal::{Hash, Secret, hash},
    phones_store::{NewRow, Phone, Store},
    phones_vapid::{is_from, public_key},
};

/// Shorter than a hub waits, also when a new token from the platform is needed.
const LONGEST: Duration = Duration::from_secs(5);
const SETUP_AGAIN_S: u64 = 15 * 60;

/// Passes encrypted notifications on to phones. It can't read them, and keeps none.
#[derive(Clone)]
pub struct Phones(Arc<Inner>);

struct Inner {
    url: Url,
    apps: Apps,
    secret: Secret,
    store: Store,
    clock: Clock,
    limits: Limits,
    counters: Counters,
    repeats: Repeats,
}

pub struct Settings {
    /// Where hubs reach this program.
    pub url: Url,
    pub apps: Apps,
    pub secret: Secret,
    pub file: PathBuf,
    pub limits: Limits,
    pub clock: Clock,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct NewPhone {
    #[serde(flatten)]
    app: AppId,
    /// What Apple or Google gave to the app.
    token: String,
    /// The public key of the only hub that may use the address.
    hub_key: String,
}

/// What a hub sent, as it arrived.
pub(crate) struct Push {
    pub(crate) authorization: String,
    pub(crate) urgency: Urgency,
    pub(crate) keep_s: u32,
    pub(crate) topic: Option<String>,
    /// The same for each try to send the same message.
    pub(crate) repeat: Option<String>,
    pub(crate) content: Vec<u8>,
}

/// What happened to a push that needs nothing more from the hub.
pub(crate) enum Passed {
    /// Apple or Google has it.
    On,
    /// It was silent, and the phone has had too many of those.
    Skipped,
}

/// Why a push went nowhere, as the hub needs to know it.
#[derive(Debug)]
pub(crate) enum NotSent {
    Unknown,
    /// The signature is missing or from somebody else.
    NotFromHub,
    Gone(String),
    Later {
        reason: String,
        after_s: u64,
    },
    Refused(String),
    Broken(Error),
}

impl From<Error> for NotSent {
    fn from(error: Error) -> Self {
        Self::Broken(error)
    }
}

impl Phones {
    pub async fn open(settings: Settings) -> anyhow::Result<Self> {
        let Settings { url, apps, secret, file, limits, clock } = settings;
        ensure!(is_protected(&url), "the address must start with https");
        let store = Store::open(&file, &secret).await?;
        let (counters, repeats) = (Counters::new(limits), Repeats::default());
        Ok(Self(Arc::new(Inner { url, apps, secret, store, clock, limits, counters, repeats })))
    }

    /// Returns the address for the phone's hub. The same phone, app and hub always get the same one.
    pub(crate) async fn register(&self, mut new: NewPhone) -> Result<Url> {
        let Inner { apps, secret, store, clock, limits, counters, .. } = &*self.0;
        if apps.get(&new.app).is_none() {
            return Err(Error::invalid("unknown_app", "This push service is not for that app."));
        }
        if !is_token(new.app.platform, &new.token) {
            return Err(Error::invalid("invalid_token", "Send the token as the phone's system gave it."));
        }
        let wrong_key = || Error::invalid("invalid_key", "Send the public key of the hub.");
        let hub_key = public_key(&new.hub_key).ok_or_else(wrong_key)?;
        new.hub_key = BASE64_URL_SAFE_NO_PAD.encode(hub_key);
        new.token = normal(new.app.platform, new.token);
        let now = clock.now_ms();
        let full = |message: &str| Error::new(ErrorKind::Limited, "too_many", message);
        counters.count(Counted::Registrations, now).map_err(|_| full("Try again in a minute."))?;
        let address = secret.address(&new)?;
        let row = hash(&[address.as_bytes()]);
        let sealed = secret.seal(&new.token, &row)?;
        let new = NewRow { address: row, app: new.app, sealed_token: sealed, hub_key: hub_key.to_vec() };
        if !store.save(new, limits.phones, now).await? {
            return Err(full("There is no room for more phones."));
        }
        self.0.url.join(&format!("/v1/push/{address}")).map_err(Error::internal)
    }

    pub(crate) async fn forget(&self, address: &str) -> Result<()> {
        self.0.store.remove(hash(&[address.as_bytes()])).await
    }

    pub(crate) async fn push(&self, address: &str, push: Push) -> Result<Passed, NotSent> {
        let Inner { secret, store, clock, counters, repeats, url, .. } = &*self.0;
        let (row, now) = (hash(&[address.as_bytes()]), clock.now_ms());
        let phone = store.find(row).await?.ok_or(NotSent::Unknown)?;
        let origin = url.origin().ascii_serialization();
        if !is_from(&push.authorization, &phone.hub_key, &origin, now / 1000) {
            return Err(NotSent::NotFromHub);
        }
        let damaged = || Error::internal(io::Error::other("a saved token is damaged"));
        let token = secret.open(&phone.sealed_token, &row).ok_or_else(damaged)?;
        let silent = push.urgency == Urgency::Silent;
        let count = |counted| {
            let reason = "Too many messages.".to_owned();
            counters.count(counted, now).map_err(|after_s| NotSent::Later { reason, after_s })
        };
        count(Counted::Address(row))?;
        count(Counted::Hub(hash(&[&phone.hub_key])))?;
        if !phone.is_proven {
            count(Counted::Unproven)?;
        }
        count(Counted::All)?;
        let same = push.repeat.as_ref().map_or(push.content.as_slice(), |repeat| repeat.as_bytes());
        let id = hash(&[&row, same]);
        match repeats.start(id, now) {
            Seen::Sent => return Ok(Passed::On),
            Seen::Sending => {
                return Err(NotSent::Later { reason: "It is being sent already.".into(), after_s: 10 });
            }
            Seen::New => {}
        }
        let is_apple = phone.app.platform == Platform::Apple;
        if silent && is_apple && counters.count(Counted::Silent(row), now).is_err() {
            // More would only make Apple hold back the others, and nothing important is silent.
            repeats.finish(&id, false);
            return Ok(Passed::Skipped);
        }
        let content = BASE64_URL_SAFE_NO_PAD.encode(&push.content);
        let message = Message { content, urgency: push.urgency, keep_s: push.keep_s, topic: push.topic };
        let phones = self.clone();
        // It goes on even if the hub hangs up, so that its next try finds out what happened.
        let sending = tokio::spawn(async move {
            let result = phones.pass_on(row, &phone, &token, &message, now).await;
            phones.0.repeats.finish(&id, result.is_ok());
            result
        });
        sending.await.map_err(|error| NotSent::Broken(Error::internal(error)))??;
        Ok(Passed::On)
    }

    async fn pass_on(
        &self,
        row: Hash,
        phone: &Phone,
        token: &str,
        message: &Message,
        now: i64,
    ) -> Result<(), NotSent> {
        let Inner { apps, store, .. } = &*self.0;
        let Some(sender) = apps.get(&phone.app) else {
            tracing::error!("the app {} is no longer in the list", phone.app.app);
            let reason = "This push service is not for that app now.".into();
            return Err(NotSent::Later { reason, after_s: SETUP_AGAIN_S });
        };
        let slow = Refusal::Later { reason: "The phone's platform is slow.".into(), after_s: 30 };
        match timeout(LONGEST, sender.send(token, message, now / 1000)).await.unwrap_or(Err(slow)) {
            Ok(()) => Ok(store.used(row, phone, now).await?),
            Err(Refusal::Gone { reason, since_ms }) => {
                if since_ms.is_some_and(|since| since < phone.registered_at_ms) {
                    // The app was installed again since then.
                    return Err(NotSent::Later { reason, after_s: 60 });
                }
                store.remove(row).await?;
                Err(NotSent::Gone(reason))
            }
            Err(Refusal::Later { reason, after_s }) => Err(NotSent::Later { reason, after_s }),
            Err(Refusal::Final { reason }) => Err(NotSent::Refused(reason)),
            Err(Refusal::Setup { reason }) => {
                tracing::error!("nothing reaches the app {}: {reason}", phone.app.app);
                Err(NotSent::Later { reason, after_s: SETUP_AGAIN_S })
            }
        }
    }

    /// Forgets phones that nobody uses, and what no longer matters. Call it now and then.
    pub async fn tidy(&self) -> Result<()> {
        let Inner { store, clock, counters, repeats, .. } = &*self.0;
        let now = clock.now_ms();
        counters.tidy(now);
        repeats.tidy(now);
        let forgotten = store.tidy(now).await?;
        if forgotten > 0 {
            tracing::info!("{forgotten} phones were unused and are forgotten");
        }
        Ok(())
    }
}

/// Apple's token becomes part of an address, so nothing else may be in it.
fn is_token(platform: Platform, token: &str) -> bool {
    match platform {
        Platform::Apple => {
            (64..=200).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_hexdigit())
        }
        Platform::Google => {
            let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-_:.".contains(&byte);
            (20..=1024).contains(&token.len()) && token.bytes().all(is_allowed)
        }
    }
}

fn normal(platform: Platform, token: String) -> String {
    if platform == Platform::Apple { token.to_ascii_lowercase() } else { token }
}
