use std::{io, net::SocketAddr, sync::Arc, time::Duration};

use huxflux_commonartifacts::{is_local, is_public};
use huxflux_kernel::{Error, Result};
use reqwest::{
    Client,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use tokio::net::lookup_host;
use url::Url;

const TO_CONNECT: Duration = Duration::from_secs(5);
/// Without any news. Whoever waits for changes gets an answer earlier.
const SILENCE: Duration = Duration::from_mins(1);

/// Looks up names at the moment of connecting, and refuses those that lead into a private network.
struct Guard {
    is_local: bool,
}

fn may_reach(address: SocketAddr, is_local: bool) -> bool {
    if is_local { address.ip().is_loopback() } else { is_public(address.ip()) }
}

impl Resolve for Guard {
    fn resolve(&self, name: Name) -> Resolving {
        let is_local = self.is_local;
        Box::pin(async move {
            let found = lookup_host((name.as_str(), 0)).await?;
            let allowed: Vec<_> = found.filter(|address| may_reach(*address, is_local)).collect();
            if allowed.is_empty() {
                return Err(io::Error::other("the name leads into a private network").into());
            }
            Ok(Box::new(allowed.into_iter()) as Addrs)
        })
    }
}

/// How the hub reaches other servers.
#[derive(Clone, Debug)]
pub(crate) struct Network {
    public: Client,
    /// Only for this computer, and only used if the user entered that.
    local: Client,
}

impl Network {
    pub(crate) fn new() -> Result<Self> {
        let client = |is_local| {
            Client::builder()
                // A redirect would take the token and the request to someone else.
                .redirect(Policy::none())
                // A proxy would look up names itself, without the guard.
                .no_proxy()
                .dns_resolver(Arc::new(Guard { is_local }))
                .connect_timeout(TO_CONNECT)
                .read_timeout(SILENCE)
                .user_agent("huxflux")
                .build()
                .map_err(Error::internal)
        };
        Ok(Self { public: client(false)?, local: client(true)? })
    }

    /// `address` has to be checked already, as `commonartifacts` does it.
    pub(crate) fn to(&self, address: &Url) -> &Client {
        if is_local(address) { &self.local } else { &self.public }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_nowhere_private() {
        for (address, is_local, expected) in [
            ("93.184.216.34:443", false, true),
            ("127.0.0.1:443", false, false),
            ("10.0.0.7:443", false, false),
            ("169.254.169.254:80", false, false),
            ("[::1]:443", false, false),
            ("127.0.0.1:80", true, true),
            ("93.184.216.34:443", true, false),
        ] {
            assert_eq!(may_reach(address.parse().unwrap(), is_local), expected, "{address} {is_local}");
        }
    }

    #[tokio::test]
    async fn a_name_of_this_computer_is_refused_when_connecting() {
        let network = Network::new().unwrap();
        // As if someone's name on the internet led here. Nothing is sent.
        let refused = network.public.get("http://localhost:9/").send().await.unwrap_err();
        assert!(format!("{refused:?}").contains("private network"), "{refused:?}");
    }
}
