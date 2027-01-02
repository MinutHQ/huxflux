//! The only way from the hub to an address of another system. What the name behind it leads to is checked each time.

use std::{
    error::Error as _,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use huxflux_kernel::{Error, Result, is_public, is_this_computer};
use reqwest::{
    Certificate, Client, RequestBuilder, StatusCode,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use url::{Host, Url};

const LONGEST_CALL: Duration = Duration::from_secs(10);

/// Looks up which addresses a name has.
#[async_trait::async_trait]
pub trait Names: Send + Sync {
    async fn addresses(&self, name: &str) -> io::Result<Vec<IpAddr>>;
}

struct SystemNames;

#[async_trait::async_trait]
impl Names for SystemNames {
    async fn addresses(&self, name: &str) -> io::Result<Vec<IpAddr>> {
        Ok(tokio::net::lookup_host((name, 0)).await?.map(|address| address.ip()).collect())
    }
}

/// Only finds addresses on the internet. They are looked up for each connection, which then uses these and no others.
struct PublicNames(Arc<dyn Names>);

impl Resolve for PublicNames {
    fn resolve(&self, name: Name) -> Resolving {
        let names = Arc::clone(&self.0);
        Box::pin(async move {
            // Never looked up, so that nobody else can answer for it.
            let found = if name.as_str() == "localhost" {
                vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()]
            } else {
                let mut found = names.addresses(name.as_str()).await?;
                found.retain(|address| is_public(*address));
                found
            };
            if found.is_empty() {
                return Err("this name leads nowhere on the internet".into());
            }
            let found: Addrs = Box::new(found.into_iter().map(|address| SocketAddr::new(address, 0)));
            Ok(found)
        })
    }
}

/// Another program on the hub's own computer can be called if the user approved exactly that.
pub(crate) fn may_reach(address: &Url) -> bool {
    let is_open = match address.host() {
        Some(Host::Ipv4(host)) => is_public(host.into()),
        Some(Host::Ipv6(host)) => is_public(host.into()),
        // What it leads to is checked when it is called.
        Some(Host::Domain(_)) => true,
        None => false,
    };
    is_open || is_this_computer(address)
}

/// Why a call failed. Says nothing that the receiver answered, because the address can be one of someone else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Unreachable,
    TimedOut,
    Encryption,
    Refused(StatusCode),
}

impl Failure {
    /// The words of MCP Events.
    pub(crate) fn category(self) -> &'static str {
        match self {
            Self::Unreachable => "connection_refused",
            Self::TimedOut => "timeout",
            Self::Encryption => "tls_error",
            Self::Refused(status) if status.is_server_error() => "http_5xx",
            Self::Refused(_) => "http_4xx",
        }
    }

    fn of(error: &reqwest::Error) -> Self {
        if error.is_timeout() {
            return Self::TimedOut;
        }
        let mut cause = error.source();
        while let Some(error) = cause {
            let wrapped = error.downcast_ref::<io::Error>();
            if wrapped.is_some_and(|error| error.kind() == io::ErrorKind::InvalidData) {
                return Self::Encryption;
            }
            // An I/O error doesn't name the one inside it as its source, but only that one's source.
            cause = match wrapped.and_then(io::Error::get_ref) {
                Some(inner) => Some(inner),
                None => error.source(),
            };
        }
        Self::Unreachable
    }
}

#[derive(Clone)]
pub struct Outbound {
    client: Client,
    /// Tests have the documents of strangers on this computer.
    loads_here: bool,
}

impl Outbound {
    pub fn new() -> Result<Self> {
        Ok(Self { loads_here: false, ..Self::with(Arc::new(SystemNames), Vec::new())? })
    }

    /// For tests: with other names, and with certificates that count in addition to the usual ones.
    pub fn with(names: Arc<dyn Names>, trusted: Vec<Certificate>) -> Result<Self> {
        let client = Client::builder()
            .timeout(LONGEST_CALL)
            .user_agent("huxflux")
            // A redirect would take the news to an address that the user has not approved.
            .redirect(Policy::none())
            // A proxy would look up the name itself, where nobody checks what it leads to.
            .no_proxy()
            .dns_resolver(PublicNames(names))
            .tls_certs_merge(trusted);
        Ok(Self { client: client.build().map_err(Error::internal)?, loads_here: true })
    }

    /// `None` if this address is in a private network.
    pub(crate) fn post(&self, address: &Url) -> Option<RequestBuilder> {
        may_reach(address).then(|| self.client.post(address.clone()))
    }

    /// Something small that a stranger names, so it can only be on the internet. `None` if it can't be had.
    pub(crate) async fn load(&self, address: &Url, most_bytes: usize) -> Option<Vec<u8>> {
        let is_outside = address.scheme() == "https" && (self.loads_here || !is_this_computer(address));
        if !is_outside || !may_reach(address) {
            return None;
        }
        let mut answer = self.client.get(address.clone()).send().await.ok()?;
        if answer.status() != StatusCode::OK {
            return None;
        }
        let mut content = Vec::new();
        while let Some(part) = answer.chunk().await.ok()? {
            content.extend_from_slice(&part);
            if content.len() > most_bytes {
                return None;
            }
        }
        Some(content)
    }
}

pub(crate) async fn send(request: Option<RequestBuilder>) -> Result<(), Failure> {
    let answer = request.ok_or(Failure::Unreachable)?.send().await.map_err(|error| Failure::of(&error))?;
    if answer.status().is_success() { Ok(()) } else { Err(Failure::Refused(answer.status())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_in_a_private_network_is_out_of_reach_however_it_is_written() {
        let may = |address: &str| may_reach(&address.parse().unwrap());
        assert!(may("https://a.dev") && may("https://1.1.1.1") && may("https://[2606:4700::1111]/x"));
        assert!(may("http://127.0.0.1:1") && may("https://localhost:1") && may("https://[::1]"));
        for wrong in ["10.0.0.1", "0xa9fea9fe", "3232235777", "[::ffff:10.0.0.1]", "[fc00::1]", "0.0.0.0"] {
            assert!(!may(&format!("https://{wrong}/x")), "{wrong}");
        }
    }

    #[tokio::test]
    async fn a_stranger_cannot_make_the_hub_look_around_at_home() {
        let port = huxflux_testkit::SecurePort::open().await;
        let (at, trusted) = (port.port(), Certificate::from_pem(port.certificate.as_bytes()).unwrap());
        let app = axum::Router::new().fallback(async || "secret");
        tokio::spawn(async move { axum::serve(port, app).await });
        let test = Outbound::with(Arc::new(SystemNames), vec![trusted]).unwrap();
        let address: Url = format!("https://localhost:{at}/x").parse().unwrap();
        assert_eq!(test.load(&address, 6).await.unwrap(), b"secret");
        assert_eq!(test.load(&address, 5).await, None, "too much");
        let real = Outbound { loads_here: false, ..test };
        assert_eq!(real.load(&address, 6).await, None);
        for wrong in ["http://a.dev/x", "https://10.0.0.1/x", "https://[::1]/x", "https://169.254.169.254/x"]
        {
            assert_eq!(real.load(&wrong.parse().unwrap(), 6).await, None, "{wrong}");
        }
    }

    #[tokio::test]
    async fn a_name_leads_only_to_the_internet() {
        struct Fixed;
        #[async_trait::async_trait]
        impl Names for Fixed {
            async fn addresses(&self, name: &str) -> io::Result<Vec<IpAddr>> {
                let found: &[&str] = match name {
                    "mixed.dev" => &["10.0.0.1", "1.1.1.1", "127.0.0.1"],
                    "inside.dev" => &["192.168.1.1", "::1"],
                    _ => &["8.8.8.8"],
                };
                Ok(found.iter().map(|address| address.parse().unwrap()).collect())
            }
        }
        let names = PublicNames(Arc::new(Fixed));
        let find = async |name: &str| {
            let found = names.resolve(name.parse().unwrap()).await.ok()?;
            Some(found.map(|address| address.ip().to_string()).collect::<Vec<_>>())
        };
        assert_eq!(find("mixed.dev").await.unwrap(), ["1.1.1.1"]);
        assert_eq!(find("inside.dev").await, None);
        assert_eq!(find("localhost").await.unwrap(), ["127.0.0.1", "::1"], "whatever others say");
        assert_eq!(find("localhost.").await.unwrap(), ["8.8.8.8"], "looked up like any other");
    }

    #[test]
    fn a_failure_is_told_in_the_words_of_the_standard() {
        let of = |status| Failure::Refused(StatusCode::from_u16(status).unwrap()).category();
        assert_eq!((of(302), of(404), of(503)), ("http_4xx", "http_4xx", "http_5xx"));
        assert_eq!(Failure::TimedOut.category(), "timeout");
    }
}
