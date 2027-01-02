//! Which address a preview gets.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use huxflux_kernel::{Error, Result, random};
use tokio::net::{TcpListener, UdpSocket};

use crate::previews_model::PreviewReach;

const TRIES: usize = 16;
/// Reserved for examples, so nobody has it. Nothing is sent there either.
const ELSEWHERE: (Ipv4Addr, u16) = (Ipv4Addr::new(192, 0, 2, 1), 9);

/// What a browser calls a preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Address {
    pub(crate) host: String,
    pub(crate) port: u16,
}

impl Address {
    /// As in the `Host` header.
    pub(crate) fn authority(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    pub(crate) fn origin(&self) -> String {
        format!("http://{}", self.authority())
    }
}

pub(crate) struct Opened {
    pub(crate) address: Address,
    pub(crate) listeners: Vec<TcpListener>,
}

/// `take` says whether a port is new, and remembers it. A page that is still open belongs to the preview before.
pub(crate) async fn listen(
    reach: PreviewReach,
    chosen: Option<&str>,
    device_port: Option<u16>,
    take: impl FnMut(u16) -> bool + Send,
) -> Result<Opened> {
    match reach {
        PreviewReach::ThisComputer => on_this_computer().await,
        PreviewReach::Network => {
            let ip = match chosen {
                Some(text) => checked(text)?,
                None => own_address().await?,
            };
            in_network(ip, take).await
        }
        PreviewReach::Device => {
            let host = match chosen {
                None => own_name()?,
                Some(text) if text == Ipv4Addr::LOCALHOST.to_string() => text.to_owned(),
                Some(_) => {
                    let text = "On a device, a preview can only be at `127.0.0.1` or a name of its own.";
                    return Err(Error::invalid("invalid_address", text));
                }
            };
            let port = device_port.filter(|port| *port > 0).ok_or_else(|| {
                Error::invalid("no_device_port", "Say at which port of its device the app listens.")
            })?;
            Ok(Opened { address: Address { host, port }, listeners: vec![] })
        }
    }
}

/// Browsers send cookies to every port of a name, so each preview gets another one.
fn own_name() -> Result<String> {
    Ok(format!("p{:016x}.localhost", u64::from_be_bytes(random::<8>()?)))
}

async fn in_network(ip: IpAddr, mut take: impl FnMut(u16) -> bool + Send) -> Result<Opened> {
    // Kept until the end, or the system could offer the same port again.
    let mut refused = Vec::new();
    for _ in 0..TRIES {
        let listener = TcpListener::bind((ip, 0)).await.map_err(|_| no_address())?;
        let port = listener.local_addr()?.port();
        if take(port) {
            let host = SocketAddr::new(ip, 0).to_string().trim_end_matches(":0").to_owned();
            return Ok(Opened { address: Address { host, port }, listeners: vec![listener] });
        }
        refused.push(listener);
    }
    Err(no_port())
}

async fn on_this_computer() -> Result<Opened> {
    let host = own_name()?;
    for _ in 0..TRIES {
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = first.local_addr()?.port();
        let listeners = match TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await {
            Ok(second) => vec![first, second],
            // A browser could go there instead, and give another program the cookie.
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => continue,
            Err(_) => vec![first],
        };
        return Ok(Opened { address: Address { host, port }, listeners });
    }
    Err(no_port())
}

fn checked(text: &str) -> Result<IpAddr> {
    let ip: IpAddr = text.trim_matches(['[', ']']).parse().map_err(|_| no_address())?;
    if is_private(ip) {
        return Ok(ip);
    }
    let text = "A preview can only be opened in a private network, never to the internet.";
    Err(Error::invalid("not_a_private_address", text))
}

/// The one that this computer uses to reach others.
async fn own_address() -> Result<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.connect(ELSEWHERE).await.map_err(|_| no_address())?;
    let ip = socket.local_addr()?.ip();
    if is_private(ip) { Ok(ip) } else { Err(no_address()) }
}

fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            // The last is what private networks over the internet use, such as Tailscale.
            let is_shared = matches!(ip.octets(), [100, 64..=127, ..]);
            ip.is_private() || ip.is_link_local() || is_shared
        }
        IpAddr::V6(ip) => ip.is_unique_local(),
    }
}

fn no_address() -> Error {
    let text = "The hub's computer has no such address in a private network.";
    Error::conflict("no_private_address", text)
}

fn no_port() -> Error {
    Error::conflict("no_free_port", "There is no free port for a preview. Close one first.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_that_the_internet_can_not_reach_are_taken() {
        for good in ["192.168.1.20", "10.0.0.3", "172.16.0.1", "169.254.3.4", "100.101.2.3", "[fd00::1]"] {
            assert!(checked(good).is_ok(), "{good}");
        }
        for (bad, code) in [
            ("8.8.8.8", "not_a_private_address"),
            ("0.0.0.0", "not_a_private_address"),
            ("::", "not_a_private_address"),
            ("127.0.0.1", "not_a_private_address"),
            ("100.128.0.1", "not_a_private_address"),
            ("2001:db8::1", "not_a_private_address"),
            ("hub.local", "no_private_address"),
        ] {
            assert_eq!(checked(bad).unwrap_err().code(), code, "{bad}");
        }
    }

    #[tokio::test]
    async fn each_preview_on_this_computer_has_a_name_of_its_own() {
        let open = async || listen(PreviewReach::ThisComputer, None, None, |_| true).await.unwrap();
        let (first, second) = (open().await, open().await);
        assert_ne!(first.address.host, second.address.host);
        for listener in first.listeners {
            let bound = listener.local_addr().unwrap();
            assert!(bound.ip().is_loopback(), "{bound}");
            assert_eq!(bound.port(), first.address.port);
        }
    }

    #[tokio::test]
    async fn a_port_that_had_a_preview_in_the_network_is_not_taken_again() {
        let mut offered = Vec::new();
        let take = |port| {
            offered.push(port);
            offered.len() == 3
        };
        let opened = in_network(Ipv4Addr::LOCALHOST.into(), take).await.unwrap();
        assert_eq!(opened.address, Address { host: "127.0.0.1".into(), port: offered[2] });
        assert_eq!(
            in_network(Ipv4Addr::LOCALHOST.into(), |_| false).await.err().unwrap().code(),
            "no_free_port"
        );
    }
}
