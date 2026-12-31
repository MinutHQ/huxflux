//! Which places a program may reach. Pure: no names are looked up here.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use huxflux_protocol::{Host, Network, plain_name};

use tokio::sync::watch;

use crate::{sandbox_back::Localhost, sandbox_credentials::Credential};

const UNENCRYPTED: u16 = 80;

/// The rules for one program.
#[derive(Clone, Debug, Default)]
pub struct Rules {
    /// What the user allows.
    pub network: Network,
    /// Places that the user named one by one. A name may lead into their own network.
    pub named: Vec<Host>,
    /// What the harness needs to work at all.
    pub harness: Vec<Host>,
    /// The hub's own address, which no list can open.
    pub hub: Option<(String, u16)>,
    /// Each opens its hosts, and is added there.
    pub credentials: Vec<Credential>,
    /// Set for a browser, which has a `localhost` of its own that nobody means. It can change while it runs.
    pub localhost: Option<watch::Receiver<Localhost>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Its address must be one on the internet.
    Internet,
    /// The user named a place in their own network.
    Anywhere,
    Refused,
}

impl Rules {
    pub(crate) fn verdict(&self, name: &str, port: u16) -> Verdict {
        if self.is_hub(name, port) {
            return Verdict::Refused;
        }
        if self.named.iter().any(|host| host.allows(name, port)) {
            return Verdict::Anywhere;
        }
        let listed = match &self.network {
            Network::Hosts(hosts) => hosts.as_slice(),
            Network::Nothing | Network::Everything => &[],
        };
        let used = self.credentials.iter().flat_map(|credential| &credential.hosts);
        let all = self.harness.iter().chain(listed).chain(used);
        let mut allowed = all.filter(|host| host.allows(name, port)).peekable();
        if allowed.peek().is_some() {
            return if allowed.any(Host::is_local) { Verdict::Anywhere } else { Verdict::Internet };
        }
        if self.network == Network::Everything { Verdict::Internet } else { Verdict::Refused }
    }

    /// What to add there. Never for the harness's own service, whose login is none of our business.
    pub(crate) fn credentials_for(&self, name: &str, port: u16) -> Vec<&Credential> {
        if port == UNENCRYPTED || self.harness.iter().any(|host| host.allows(name, port)) {
            return Vec::new();
        }
        let fits = |credential: &&Credential| credential.hosts.iter().any(|host| host.allows(name, port));
        self.credentials.iter().filter(fits).collect()
    }

    fn is_hub(&self, name: &str, port: u16) -> bool {
        self.hub.as_ref().is_some_and(|(hub, own)| *own == port && plain_name(hub) == plain_name(name))
    }

    pub(crate) fn is_hubs_port(&self, port: u16) -> bool {
        self.hub.as_ref().is_some_and(|(_, own)| *own == port)
    }

    /// Checked for the address that a name turned out to have, because anyone can give a name any address.
    pub(crate) fn may_connect(&self, verdict: Verdict, address: IpAddr, port: u16) -> bool {
        let is_hubs_port = self.is_hubs_port(port);
        match verdict {
            Verdict::Refused => false,
            Verdict::Internet => is_public(address),
            Verdict::Anywhere if is_public(address) => true,
            Verdict::Anywhere if is_hubs_port && is_this_machine(address) => false,
            Verdict::Anywhere => !is_link_local(address),
        }
    }
}

/// The hub can be reached under every address of its machine. This can't tell which those are, so on the hub's port
/// all in the user's own network are refused.
fn is_this_machine(address: IpAddr) -> bool {
    !is_public(address)
}

/// Clouds give out credentials there.
fn is_link_local(address: IpAddr) -> bool {
    match embedded(address) {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_unicast_link_local(),
    }
}

fn is_public(address: IpAddr) -> bool {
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
                || (a, b, c) == (192, 0, 0))
        }
        // Only this part of the address space is used on the internet.
        IpAddr::V6(v6) => v6.segments().first().is_some_and(|first| first & 0xe000 == 0x2000),
    }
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

    fn rules(network: Network) -> Rules {
        let harness = vec!["api.harness.dev".parse().unwrap()];
        Rules { network, harness, hub: Some(("localhost".into(), 4380)), ..Rules::default() }
    }

    fn hosts(hosts: &[&str]) -> Network {
        Network::Hosts(hosts.iter().map(|host| host.parse().unwrap()).collect())
    }

    #[test]
    fn only_what_is_listed_is_open() {
        let listed = rules(hosts(&["example.com", "localhost:5432"]));
        assert_eq!(listed.verdict("example.com", 443), Verdict::Internet);
        assert_eq!(listed.verdict("localhost", 5432), Verdict::Anywhere);
        assert_eq!(listed.verdict("other.com", 443), Verdict::Refused);
        assert_eq!(rules(Network::Nothing).verdict("example.com", 443), Verdict::Refused);
        assert_eq!(rules(Network::Nothing).verdict("api.harness.dev", 443), Verdict::Internet);
        assert_eq!(rules(Network::Everything).verdict("other.com", 22), Verdict::Internet);
    }

    #[test]
    fn a_place_that_the_user_named_can_be_in_their_network() {
        let named = vec!["code.example.com".parse().unwrap(), "me.example.com:4380".parse().unwrap()];
        let rules = Rules { named, ..rules(Network::Nothing) };
        let verdict = rules.verdict("code.example.com", 443);
        assert!(rules.may_connect(verdict, "10.1.2.3".parse().unwrap(), 443));
        assert!(!rules.may_connect(verdict, "169.254.169.254".parse().unwrap(), 443), "never the cloud's");
        assert_eq!(rules.verdict("other.example.com", 443), Verdict::Refused);
        let hub = rules.verdict("me.example.com", 4380);
        assert!(!rules.may_connect(hub, "10.1.2.3".parse().unwrap(), 4380), "it can be the hub");
    }

    #[test]
    fn a_credential_opens_its_hosts_and_is_only_for_those() {
        let mut rules = rules(hosts(&["example.com"]));
        let hosts = ["*.code.dev", "api.harness.dev"].map(|host| host.parse().unwrap()).into();
        rules.credentials.push(Credential::new(hosts, Vec::new(), "authorization", "Bearer x").unwrap());
        assert_eq!(rules.verdict("api.code.dev", 443), Verdict::Internet);
        let count = |name, port| rules.credentials_for(name, port).len();
        assert_eq!(count("api.code.dev", 443), 1);
        for (name, port) in [("api.code.dev", 80), ("example.com", 443), ("api.harness.dev", 443)] {
            assert_eq!(count(name, port), 0, "{name}:{port}");
        }
    }

    #[test]
    fn nothing_opens_the_hub() {
        let everything = rules(Network::Everything);
        assert_eq!(everything.verdict("LOCALHOST.", 4380), Verdict::Refused);
        let own = rules(hosts(&["localhost:4380", "127.0.0.1:4380", "me.local:4380"]));
        assert_eq!(own.verdict("localhost", 4380), Verdict::Refused);
        for (name, address) in [("127.0.0.1", "127.0.0.1"), ("me.local", "192.168.1.5")] {
            let verdict = own.verdict(name, 4380);
            assert!(!own.may_connect(verdict, address.parse().unwrap(), 4380), "{name}");
        }
    }

    #[test]
    fn a_name_on_the_internet_can_not_lead_into_the_users_network() {
        let rules = rules(Network::Everything);
        for address in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "::",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::127.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "224.0.0.1",
            "ff02::1",
        ] {
            assert!(!rules.may_connect(Verdict::Internet, address.parse().unwrap(), 443), "{address}");
        }
        for address in ["1.1.1.1", "2606:4700::1111", "::ffff:1.1.1.1"] {
            assert!(rules.may_connect(Verdict::Internet, address.parse().unwrap(), 443), "{address}");
        }
        let may = |address: &str| rules.may_connect(Verdict::Anywhere, address.parse().unwrap(), 80);
        assert!(may("192.168.1.1") && may("127.0.0.1") && !may("169.254.169.254") && !may("fe80::1"));
    }
}
