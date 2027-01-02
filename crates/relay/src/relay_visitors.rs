//! How much each network address may ask of hubs. Anyone can come here, so nobody may take all the room.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tokio::time::Instant;

const WINDOW: Duration = Duration::from_mins(1);

pub(crate) struct Visitors {
    /// Of each address at once.
    open: usize,
    /// Of each address in a minute, because each one costs the hub a handshake.
    started: usize,
    seen: Arc<Mutex<Seen>>,
}

struct Seen {
    addresses: HashMap<IpAddr, Visitor>,
    tidied: Instant,
}

struct Visitor {
    open: usize,
    started: usize,
    since: Instant,
}

/// One connection. It counts until this is dropped.
pub(crate) struct Visit {
    address: IpAddr,
    seen: Arc<Mutex<Seen>>,
}

/// Whoever has one address of IPv6 usually has a whole network of them.
fn network(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => {
            let bits = address.to_bits() & (u128::MAX << 64);
            IpAddr::V6(Ipv6Addr::from_bits(bits))
        }
        address @ IpAddr::V4(_) => address,
    }
}

impl Visitors {
    pub(crate) fn new(open: usize, started: usize) -> Self {
        let seen = Seen { addresses: HashMap::new(), tidied: Instant::now() };
        Self { open, started, seen: Arc::new(Mutex::new(seen)) }
    }

    /// `None` if this address has too many.
    pub(crate) fn enter(&self, address: IpAddr) -> Option<Visit> {
        let (address, now) = (network(address), Instant::now());
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if now.duration_since(seen.tidied) >= WINDOW {
            seen.addresses
                .retain(|_, visitor| visitor.open > 0 || now.duration_since(visitor.since) < WINDOW);
            seen.tidied = now;
        }
        let visitor = seen.addresses.entry(address).or_insert(Visitor { open: 0, started: 0, since: now });
        if now.duration_since(visitor.since) >= WINDOW {
            (visitor.since, visitor.started) = (now, 0);
        }
        if visitor.open >= self.open || visitor.started >= self.started {
            return None;
        }
        visitor.open += 1;
        visitor.started += 1;
        Some(Visit { address, seen: Arc::clone(&self.seen) })
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(visitor) = seen.addresses.get_mut(&self.address) {
            visitor.open -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::advance;

    use super::*;

    fn at(address: &str) -> IpAddr {
        address.parse().unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_gets_its_share_and_leaves_the_others_theirs() {
        let visitors = Visitors::new(2, 3);
        let one = visitors.enter(at("192.0.2.1")).unwrap();
        let _two = visitors.enter(at("::ffff:192.0.2.1")).unwrap();
        assert!(visitors.enter(at("192.0.2.1")).is_none(), "two at once");
        assert!(visitors.enter(at("192.0.2.2")).is_some());
        drop(one);
        drop(visitors.enter(at("192.0.2.1")).unwrap());
        assert!(visitors.enter(at("192.0.2.1")).is_none(), "three in a minute");
        advance(WINDOW).await;
        drop(visitors.enter(at("192.0.2.1")).unwrap());
        assert_eq!(visitors.seen.lock().unwrap().addresses.len(), 1, "who left is forgotten");
    }

    #[tokio::test(start_paused = true)]
    async fn a_network_of_ipv6_counts_as_one() {
        let visitors = Visitors::new(1, 10);
        let _one = visitors.enter(at("2001:db8:0:1::1")).unwrap();
        assert!(visitors.enter(at("2001:db8:0:1:ffff::2")).is_none());
        assert!(visitors.enter(at("2001:db8:0:2::1")).is_some());
    }
}
