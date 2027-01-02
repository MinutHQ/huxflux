//! The hub's web address at its relay, for agents outside. Off until the user turns it on.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use huxflux_kernel::Result;
use rustls::ServerConfig;
use serde::Serialize;
use tokio::sync::Notify;
use url::Url;
use utoipa::ToSchema;

/// Let's Encrypt.
pub(crate) const USUAL_ISSUER: &str = "https://acme-v02.api.letsencrypt.org/directory";
/// The protocol with which the issuer checks that the name is ours (RFC 8737).
pub(crate) const CHALLENGE: &[u8] = b"acme-tls/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = OutsideState)]
pub enum OutsideState {
    /// Nobody can come.
    Off,
    /// The relay hasn't said the address yet.
    Connecting,
    /// This relay gives hubs no web address. Its host has to set it up.
    NotOffered,
    /// The hub has no certificate that is valid now, and gets one.
    Preparing,
    Open,
}

/// One that the hub got for this address. If a public list has another one, somebody else got it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = OutsideCertificate)]
pub struct Certificate {
    pub serial: String,
    pub from_ms: i64,
    pub ends_at_ms: i64,
}

/// How agents outside reach this hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = Outside)]
pub struct Outside {
    pub state: OutsideState,
    /// Such as `https://….hubs.example.com`. Everybody can see it, because certificates are listed publicly.
    pub address: Option<String>,
    /// Why the last try to get a certificate failed.
    pub problem: Option<String>,
    /// The newest first.
    pub certificates: Vec<Certificate>,
}

/// What the user chose, and how it goes with the issuer.
#[derive(Clone)]
pub(crate) struct Setting {
    pub(crate) is_on: bool,
    pub(crate) issuer: Url,
    pub(crate) account: Option<String>,
    pub(crate) failures: u32,
    pub(crate) problem: Option<String>,
    pub(crate) again_at_ms: Option<i64>,
}

/// A certificate with its key.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Issued {
    pub(crate) about: Certificate,
    /// In the PEM format, like the key.
    pub(crate) chain: String,
    pub(crate) key: String,
}

impl Certificate {
    /// After two thirds of its life, whatever that is. Issuers make it shorter over the years.
    pub(crate) fn renew_at_ms(&self) -> i64 {
        self.from_ms + (self.ends_at_ms - self.from_ms) / 3 * 2
    }

    pub(crate) fn is_valid(&self, now_ms: i64) -> bool {
        now_ms < self.ends_at_ms
    }
}

/// How long to wait after this many failures. Let's Encrypt allows five in an hour.
pub(crate) fn wait_after(failures: u32) -> Duration {
    match failures {
        0 | 1 => Duration::from_mins(15),
        2 => Duration::from_hours(1),
        3 => Duration::from_hours(6),
        _ => Duration::from_hours(24),
    }
}

/// Where the relay says that strangers come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WebAddress {
    pub(crate) name: String,
    /// With the port, if it is an unusual one.
    pub(crate) authority: String,
}

impl WebAddress {
    /// `None` for anything but a plain address with a name.
    pub(crate) fn read(text: &str) -> Option<Self> {
        let url = Url::parse(text).ok()?;
        let name = url.domain()?.to_owned();
        let authority = url.port().map_or_else(|| name.clone(), |port| format!("{name}:{port}"));
        (url.as_str() == format!("https://{authority}/")).then_some(Self { name, authority })
    }

    pub(crate) fn url(&self) -> String {
        format!("https://{}", self.authority)
    }
}

/// What strangers find now. Shared between the connection to the relay and the API.
#[derive(Clone, Default)]
pub(crate) struct Doorway {
    now: Arc<Mutex<Now>>,
    /// The relay said another address.
    pub(crate) told: Arc<Notify>,
}

#[derive(Default)]
struct Now {
    /// The relay has said the address, or that it gives none.
    is_told: bool,
    /// Counts up with each change of what the relay said.
    version: u64,
    address: Option<WebAddress>,
    certificate: Option<(Certificate, Arc<ServerConfig>)>,
    challenge: Option<Arc<ServerConfig>>,
    is_asking: bool,
    /// What apps heard last.
    known: Option<Outside>,
}

/// For one connection.
pub(crate) enum Welcome {
    /// The issuer looks whether the name is ours.
    Challenge(Arc<ServerConfig>),
    Stranger(Arc<ServerConfig>, WebAddress),
}

impl Doorway {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// For another relay, or none.
    pub(crate) fn forget(&self) {
        let mut now = self.now();
        *now = Now { version: now.version + 1, ..Now::default() };
    }

    pub(crate) fn set_address(&self, address: Option<WebAddress>) {
        let mut now = self.now();
        if !now.is_told || now.address != address {
            *now = Now { is_told: true, address, version: now.version + 1, ..Now::default() };
            self.told.notify_one();
        }
    }

    /// With its version.
    pub(crate) fn address(&self) -> (Option<WebAddress>, u64) {
        let now = self.now();
        (now.address.clone(), now.version)
    }

    pub(crate) fn is_asking(&self) -> bool {
        self.now().is_asking
    }

    pub(crate) fn set_certificate(&self, certificate: Option<(Certificate, Arc<ServerConfig>)>) {
        self.now().certificate = certificate;
    }

    /// The hub gets a certificate until this is dropped.
    pub(crate) fn asking(&self) -> impl Drop {
        self.now().is_asking = true;
        Asking(self.clone())
    }

    /// Whether it is different from what apps heard last.
    pub(crate) fn is_news(&self, outside: &Outside) -> bool {
        self.now().known.replace(outside.clone()).as_ref() != Some(outside)
    }

    /// It answers the issuer until this is dropped.
    pub(crate) fn answer_issuer(&self, challenge: Arc<ServerConfig>) -> impl Drop {
        self.now().challenge = Some(challenge);
        Answering(self.clone())
    }

    /// `None` if nobody may come in this way.
    pub(crate) fn welcome<'a>(
        &self,
        server_name: Option<&str>,
        protocols: impl IntoIterator<Item = &'a [u8]>,
        now_ms: i64,
    ) -> Option<Welcome> {
        let now = self.now();
        let address = now.address.clone()?;
        if !server_name?.eq_ignore_ascii_case(&address.name) {
            return None;
        }
        if protocols.into_iter().any(|protocol| protocol == CHALLENGE) {
            return now.challenge.clone().map(Welcome::Challenge);
        }
        let (certificate, config) = now.certificate.as_ref()?;
        certificate.is_valid(now_ms).then(|| Welcome::Stranger(Arc::clone(config), address))
    }

    /// `read` gets the setting as it is saved. A try can begin or end meanwhile, which would look like one that a
    /// restart has interrupted.
    pub(crate) fn overview(
        &self,
        read: impl FnOnce() -> Result<Option<Setting>>,
        certificates: Vec<Certificate>,
        now_ms: i64,
    ) -> Result<Outside> {
        let was_asking = self.is_asking();
        let setting = read()?;
        let Some(setting) = setting.filter(|setting| setting.is_on) else {
            return Ok(Outside { state: OutsideState::Off, address: None, problem: None, certificates });
        };
        let now = self.now();
        let state = match (&now.address, &now.certificate) {
            _ if !now.is_told => OutsideState::Connecting,
            (None, _) => OutsideState::NotOffered,
            (_, Some((certificate, _))) if certificate.is_valid(now_ms) => OutsideState::Open,
            _ => OutsideState::Preparing,
        };
        let address = now.address.as_ref().map(WebAddress::url);
        let interrupted =
            || (setting.failures > 0 && !was_asking).then(|| "The last try was interrupted.".to_owned());
        let problem = setting.problem.clone().or_else(interrupted).filter(|_| !now.is_asking);
        Ok(Outside { state, address, problem, certificates })
    }
}

struct Answering(Doorway);

impl Drop for Answering {
    fn drop(&mut self) {
        self.0.now().challenge = None;
    }
}

struct Asking(Doorway);

impl Drop for Asking {
    fn drop(&mut self) {
        self.0.now().is_asking = false;
    }
}

#[cfg(test)]
mod tests {
    use rustls::{crypto::aws_lc_rs::default_provider, server::ResolvesServerCertUsingSni};

    use super::*;

    const NAME: &str = "one.hubs.example.com";

    fn config() -> Arc<ServerConfig> {
        let config = ServerConfig::builder_with_provider(Arc::new(default_provider()));
        let config = config.with_safe_default_protocol_versions().unwrap().with_no_client_auth();
        Arc::new(config.with_cert_resolver(Arc::new(ResolvesServerCertUsingSni::new())))
    }

    fn valid_until(ends_at_ms: i64) -> Certificate {
        Certificate { serial: "1".into(), from_ms: 0, ends_at_ms }
    }

    #[test]
    fn only_the_own_name_is_welcome_and_only_with_a_valid_certificate() {
        let doorway = Doorway::default();
        let http: [&[u8]; 1] = [b"http/1.1"];
        let is_open = |name: Option<&str>, now| matches!(doorway.welcome(name, http, now), Some(Welcome::Stranger(_, address)) if address.name == NAME);
        doorway.set_certificate(Some((valid_until(10), config())));
        assert!(!is_open(Some(NAME), 9), "the relay hasn't given this name");
        doorway.set_address(WebAddress::read(&format!("https://{NAME}")));
        assert!(!is_open(Some(NAME), 9), "a certificate is for one address");
        doorway.set_certificate(Some((valid_until(10), config())));
        assert!(is_open(Some(NAME), 9) && is_open(Some("ONE.hubs.example.com"), 9));
        assert!(!is_open(Some(NAME), 10) && !is_open(None, 9) && !is_open(Some("two.hubs.example.com"), 9));
    }

    #[test]
    fn the_issuer_gets_its_answer_only_while_it_was_asked() {
        let doorway = Doorway::default();
        doorway.set_address(WebAddress::read(&format!("https://{NAME}")));
        doorway.set_certificate(Some((valid_until(10), config())));
        let asks = || doorway.welcome(Some(NAME), [CHALLENGE], 0);
        assert!(asks().is_none());
        let answering = doorway.answer_issuer(config());
        assert!(matches!(asks(), Some(Welcome::Challenge(_))));
        drop(answering);
        assert!(asks().is_none());
    }

    #[test]
    fn a_try_that_ends_or_begins_during_a_look_was_not_interrupted() {
        let doorway = Doorway::default();
        doorway.set_address(WebAddress::read(&format!("https://{NAME}")));
        let begun = || Setting {
            is_on: true,
            issuer: Url::parse(USUAL_ISSUER).unwrap(),
            account: None,
            failures: 1,
            problem: None,
            again_at_ms: Some(1),
        };
        let problem = |setting: Setting| doorway.overview(|| Ok(Some(setting)), vec![], 0).unwrap().problem;
        assert_eq!(problem(begun()).unwrap(), "The last try was interrupted.");
        let asking = doorway.asking();
        let ends = doorway.overview(
            || {
                drop(asking);
                Ok(Some(begun()))
            },
            vec![],
            0,
        );
        assert_eq!(ends.unwrap().problem, None);
        let mut asking = None;
        let begins = doorway.overview(
            || {
                asking = Some(doorway.asking());
                Ok(Some(begun()))
            },
            vec![],
            0,
        );
        assert_eq!(begins.unwrap().problem, None);
    }

    #[test]
    fn an_address_is_a_name_and_nothing_else() {
        let read = |text: &str| WebAddress::read(text).map(|address| (address.url(), address.name));
        assert_eq!(read("https://a.example"), Some(("https://a.example".into(), "a.example".into())));
        assert_eq!(read("https://a.example:8443").unwrap().0, "https://a.example:8443");
        for wrong in
            ["http://a.example", "https://127.0.0.1", "https://a.example/x", "https://u@a.example", "a"]
        {
            assert!(read(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn it_renews_early_and_waits_longer_after_each_failure() {
        let ninety_days = Certificate { serial: "1".into(), from_ms: 30, ends_at_ms: 120 };
        assert_eq!(ninety_days.renew_at_ms(), 90);
        let waits: Vec<_> = (0..6).map(wait_after).collect();
        assert!(waits.is_sorted() && waits.iter().all(|wait| *wait >= Duration::from_mins(15)));
    }
}
