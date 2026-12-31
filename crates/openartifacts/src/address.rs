//! Which addresses a client may use. An address comes from a person or from another server, so it can be meant to
//! make the client ask something inside of its own network, or send a token to someone else.

use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

use url::{Host, Url};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadAddress {
    NotAnAddress,
    NotHttps,
    /// It leads into someone's own network.
    Private,
    /// It belongs to someone else than the address that the person entered.
    OtherOrigin,
}

impl fmt::Display for BadAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAnAddress => "This is not the address of a server.",
            Self::NotHttps => "The address has to start with https://.",
            Self::Private => "This address is in a private network.",
            Self::OtherOrigin => "The server names an address that isn't its own.",
        })
    }
}

impl std::error::Error for BadAddress {}

fn is_localhost(address: &Url) -> bool {
    match address.host() {
        Some(Host::Domain(name)) => name.trim_end_matches('.') == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn check(address: &Url, may_be_local: bool) -> Result<(), BadAddress> {
    if !address.username().is_empty() || address.password().is_some() {
        return Err(BadAddress::NotAnAddress);
    }
    if is_localhost(address) {
        let is_web = matches!(address.scheme(), "http" | "https");
        return if may_be_local && is_web { Ok(()) } else { Err(BadAddress::Private) };
    }
    if address.scheme() != "https" {
        return Err(BadAddress::NotHttps);
    }
    match address.host() {
        // A name can still lead to a private address. Check that with `is_public` when it is looked up.
        Some(Host::Domain(_)) => Ok(()),
        Some(Host::Ipv4(ip)) if is_public(ip.into()) => Ok(()),
        Some(Host::Ipv6(ip)) if is_public(ip.into()) => Ok(()),
        Some(_) => Err(BadAddress::Private),
        None => Err(BadAddress::NotAnAddress),
    }
}

/// The address of a server as a person entered it. Only this one may be on their own computer.
pub fn entered(text: &str) -> Result<Url, BadAddress> {
    let text = text.trim();
    let with_scheme = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
    let mut address: Url = with_scheme.parse().map_err(|_| BadAddress::NotAnAddress)?;
    check(&address, true)?;
    address.set_path("/");
    address.set_query(None);
    address.set_fragment(None);
    Ok(address)
}

/// Whether names for this server may lead to the person's own computer.
pub fn is_local(address: &Url) -> bool {
    is_localhost(address)
}

/// Where the API is, from the server's description. `api` can be a path. Ends with `/`.
pub fn api_address(entered: &Url, api: &str) -> Result<Url, BadAddress> {
    let mut address = entered.join(api).map_err(|_| BadAddress::NotAnAddress)?;
    check(&address, true)?;
    if address.origin() != entered.origin() {
        return Err(BadAddress::OtherOrigin);
    }
    address.set_query(None);
    address.set_fragment(None);
    if !address.path().ends_with('/') {
        address.set_path(&format!("{}/", address.path()));
    }
    Ok(address)
}

/// Another address that a server names: its file storage, or where to sign in. `server` is the one that was entered.
/// Never send the token for the server there.
pub fn elsewhere(server: &Url, address: &str) -> Result<Url, BadAddress> {
    let address = server.join(address).map_err(|_| BadAddress::NotAnAddress)?;
    // A server on this computer can use others here, such as while it is developed.
    check(&address, is_localhost(server))?;
    Ok(address)
}

/// Whether an address can belong to a server on the internet. Check it with what a name leads to, at the moment of
/// connecting, because the next answer can be another one.
pub fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !matches!(
        (a, b, c),
        (0 | 10 | 127 | 224.., ..)
            | (100, 64..=127, _)
            | (169, 254, _)
            | (172, 16..=31, _)
            | (192, 0, 0 | 2)
            | (192, 88, 99)
            | (192, 168, _)
            | (198, 18 | 19, _)
            | (198, 51, 100)
            | (203, 0, 113)
    )
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    let inner = |high: u16, low: u16| is_public_v4((u32::from(high) << 16 | u32::from(low)).into());
    match address.segments() {
        // An IPv4 address inside of an IPv6 one, also as networks without IPv4 write it.
        [0, 0, 0, 0, 0, 0xffff, high, low]
        | [0x64, 0xff9b, 0, 0, 0, 0, high, low]
        | [0x2002, high, low, ..] => inner(high, low),
        // Tunnels, documentation and tests.
        [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x3fff, 0..=0xfff, ..] => false,
        [first, ..] => first & 0xe000 == 0x2000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_enters_a_server_and_nothing_else() {
        let read = |text: &str| entered(text).map(String::from);
        assert_eq!(read(" agents.acme.com "), Ok("https://agents.acme.com/".into()));
        assert_eq!(read("https://acme.com:8443/a?b#c"), Ok("https://acme.com:8443/".into()));
        assert_eq!(read("http://localhost:4380"), Ok("http://localhost:4380/".into()));
        assert_eq!(read("http://127.0.0.1:4380"), Ok("http://127.0.0.1:4380/".into()));
        for (wrong, why) in [
            ("http://acme.com", BadAddress::NotHttps),
            ("ftp://acme.com", BadAddress::NotHttps),
            ("https://192.168.1.2", BadAddress::Private),
            ("https://169.254.169.254", BadAddress::Private),
            ("https://0x0a000001", BadAddress::Private),
            ("https://[fd00::1]", BadAddress::Private),
            ("https://[::ffff:10.0.0.1]", BadAddress::Private),
            ("https://me:secret@acme.com", BadAddress::NotAnAddress),
            ("", BadAddress::NotAnAddress),
        ] {
            assert_eq!(read(wrong), Err(why), "{wrong}");
        }
    }

    #[test]
    fn the_token_stays_with_the_server_that_was_entered() {
        let server = entered("https://acme.com").unwrap();
        let read = |api: &str| api_address(&server, api).map(String::from);
        assert_eq!(read("https://acme.com/api/v1"), Ok("https://acme.com/api/v1/".into()));
        assert_eq!(read("/api/v1/?x"), Ok("https://acme.com/api/v1/".into()));
        for (wrong, why) in [
            ("https://evil.example/api", BadAddress::OtherOrigin),
            ("//evil.example/api", BadAddress::OtherOrigin),
            ("https://acme.com:444/api", BadAddress::OtherOrigin),
            ("https://api.acme.com/", BadAddress::OtherOrigin),
            ("http://acme.com/api", BadAddress::NotHttps),
            ("http://localhost/api", BadAddress::OtherOrigin),
        ] {
            assert_eq!(read(wrong), Err(why), "{wrong}");
        }
    }

    #[test]
    fn a_server_on_the_internet_can_not_send_anyone_into_a_private_network() {
        let (far, near) = (entered("https://acme.com").unwrap(), entered("http://localhost:1").unwrap());
        assert!(elsewhere(&far, "https://files.example/a?key=1").is_ok());
        for wrong in
            ["http://localhost:4380/", "https://127.0.0.1/", "https://10.0.0.1/a", "http://a.example/"]
        {
            assert!(elsewhere(&far, wrong).is_err(), "{wrong}");
        }
        assert!(elsewhere(&near, "http://localhost:2/a").is_ok());
        assert!(elsewhere(&near, "https://192.168.1.2/a").is_err());
        assert!(!is_local(&far) && is_local(&near));
        assert!(is_local(&"http://localhost.:1".parse().unwrap()));
    }
}
