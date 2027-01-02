use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use url::{Host, Url};

pub fn is_this_computer(address: &Url) -> bool {
    let host = address.host_str().unwrap_or_default().trim_matches(['[', ']']);
    host == "localhost" || host.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}

/// Nobody on the way can read what is sent there.
pub fn is_protected(address: &Url) -> bool {
    address.scheme() == "https" || (address.scheme() == "http" && is_this_computer(address))
}

/// Clouds give out credentials there.
pub fn is_link_local(address: IpAddr) -> bool {
    match embedded(address) {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_unicast_link_local(),
    }
}

/// On the internet, and not in anyone's own network or reserved for something else.
pub fn is_public(address: IpAddr) -> bool {
    match embedded(address) {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            let is_shared = a == 100 && (64..128).contains(&b);
            let is_test = a == 198 && (18..20).contains(&b);
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || is_shared
                || is_test
                || a == 0
                || a >= 224
                || matches!((a, b, c), (192, 0, 0) | (192, 88, 99)))
        }
        // Only this part of the address space is used on the internet, except for what documents and tunnels use.
        IpAddr::V6(v6) => match v6.segments() {
            [0x2001, second, ..] => second >= 0x200 && second != 0xdb8,
            [first, second, ..] => first & 0xe000 == 0x2000 && !(first == 0x3fff && second < 0x1000),
        },
    }
}

/// The site of a web page on the internet, such as `https://example.com`. Its pages share what the user is signed in
/// to. Anything in the user's own network has none, and neither does a name without a dot.
pub fn public_site(address: &Url) -> Option<String> {
    if !matches!(address.scheme(), "http" | "https") {
        return None;
    }
    let is_outside = match address.host()? {
        Host::Ipv4(v4) => is_public(v4.into()),
        Host::Ipv6(v6) => is_public(v6.into()),
        Host::Domain(name) => {
            let name = name.trim_end_matches('.');
            let last = name.rsplit_once('.').map(|(_, last)| last);
            last.is_some_and(|last| !["localhost", "local", "internal", "lan", "arpa"].contains(&last))
        }
    };
    is_outside.then(|| address.origin().ascii_serialization())
}

/// Some IPv6 addresses only carry an IPv4 one.
fn embedded(address: IpAddr) -> IpAddr {
    let IpAddr::V6(v6) = address else { return address };
    let of = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        IpAddr::V4(Ipv4Addr::new(a, b, c, d))
    };
    match v6.segments() {
        [0, 0, 0, 0, 0, 0 | 0xffff, high, low] if v6 != Ipv6Addr::LOCALHOST => of(high, low),
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] | [0x2002, high, low, ..] => of(high, low),
        _ => address,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_on_the_internet_and_nothing_else_of_an_address_counts() {
        for (address, site) in [
            ("https://a.dev/x?y#z", Some("https://a.dev")),
            ("https://a.dev:443", Some("https://a.dev")),
            ("http://a.dev:8080/", Some("http://a.dev:8080")),
            ("https://bank.com@evil.dev/", Some("https://evil.dev")),
            ("https://bücher.example", Some("https://xn--bcher-kva.example")),
            ("https://1.1.1.1", Some("https://1.1.1.1")),
            ("http://localhost:3000", None),
            ("http://app.localhost.", None),
            ("http://router", None),
            ("http://nas.local", None),
            ("http://127.1", None),
            ("http://192.168.1.1", None),
            ("http://169.254.169.254", None),
            ("http://[::1]", None),
            ("http://[::ffff:10.0.0.1]", None),
            ("ftp://a.dev", None),
            ("chrome://settings", None),
            ("javascript:alert(1)", None),
            ("blob:https://a.dev/1", None),
        ] {
            assert_eq!(public_site(&address.parse().unwrap()).as_deref(), site, "{address}");
        }
    }

    #[test]
    fn only_this_computer_is_reached_without_encryption() {
        for (address, here, protected) in [
            ("http://127.0.0.1:4380", true, true),
            ("http://[::1]:4380", true, true),
            ("http://localhost", true, true),
            ("https://hub.example.com", false, true),
            ("http://192.168.1.2:4380", false, false),
            ("http://localhost.example.com", false, false),
            ("ftp://127.0.0.1", true, false),
        ] {
            let address = address.parse().unwrap();
            assert_eq!((is_this_computer(&address), is_protected(&address)), (here, protected), "{address}");
        }
    }

    #[test]
    fn an_address_that_belongs_to_a_network_of_ones_own_is_not_public() {
        let public = |address: &str| is_public(address.parse().unwrap());
        for address in ["1.1.1.1", "2606:4700::1111", "2001:4860:4860::8888", "::ffff:1.1.1.1"] {
            assert!(public(address), "{address}");
        }
        for address in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "192.88.99.1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
            "::",
            "fc00::1",
            "fe80::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "2001::1",
            "2001:db8::1",
            "3fff::1",
        ] {
            assert!(!public(address), "{address}");
        }
    }
}
