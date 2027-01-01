//! Listening sockets, as Linux writes them and as a Mac has them.

#[cfg(any(target_os = "linux", test))]
use std::io::{self, BufRead};
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Socket {
    pub(crate) address: IpAddr,
    pub(crate) port: u16,
    pub(crate) inode: u64,
}

/// Where to connect, and which socket answers there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub address: SocketAddr,
    pub socket: u64,
}

/// A way to one of `ours` at this port. None if something else could answer there instead.
pub(crate) fn way_to(sockets: &[Socket], port: u16, ours: &HashSet<u64>) -> Option<Way> {
    let at_port = || sockets.iter().filter(|socket| socket.port == port);
    at_port().filter(|socket| ours.contains(&socket.inode)).find_map(|own| {
        let address = match own.address {
            IpAddr::V4(any) if any.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(any) if any.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
            exact => exact,
        };
        let can_answer = |socket: &&Socket| match socket.address {
            IpAddr::V4(any) if any.is_unspecified() => address.is_ipv4(),
            // It can take connections of both kinds.
            IpAddr::V6(any) if any.is_unspecified() => true,
            exact => exact == address,
        };
        let is_ours = at_port().filter(can_answer).all(|socket| ours.contains(&socket.inode));
        is_ours.then(|| Way { address: SocketAddr::new(address, port), socket: own.inode })
    })
}

/// A socket of a Mac. None if it doesn't listen. The port is in the order of the network, in the first half.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn of_mac(state: i32, versions: u8, port: i32, address: [u8; 16], socket: u64) -> Option<Socket> {
    const LISTENS: i32 = 1;
    const VERSION_6: u8 = 2;
    let [first, second, ..] = port.to_le_bytes();
    let address = Ipv6Addr::from(address);
    let address = if versions & VERSION_6 == 0 {
        // An older one is at the end, after zeros.
        let [.., a, b, c, d] = address.octets();
        Ipv4Addr::new(a, b, c, d).into()
    } else {
        address.into()
    };
    let port = u16::from_be_bytes([first, second]);
    (state == LISTENS).then_some(Socket { address, port, inode: socket })
}

#[cfg(any(target_os = "linux", test))]
const LISTENING: &str = "0A";

/// Those that listen come first, so a computer with many connections costs no more to read.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn listening(text: impl BufRead) -> io::Result<Vec<Socket>> {
    let mut found = Vec::new();
    for line in text.lines().skip(1) {
        let line = line?;
        let mut fields = line.split_ascii_whitespace();
        let (Some(local), Some(LISTENING)) = (fields.nth(1), fields.nth(1)) else { break };
        let inode = fields.nth(5).and_then(|inode| inode.parse().ok());
        if let (Some((address, port)), Some(inode)) = (place(local), inode) {
            found.push(Socket { address, port, inode });
        }
    }
    Ok(found)
}

/// Such as `0100007F:0BB8`. Addresses are in the order of the processor, in parts of four bytes.
#[cfg(any(target_os = "linux", test))]
fn place(text: &str) -> Option<(IpAddr, u16)> {
    let (address, port) = text.split_once(':')?;
    let four = |at: usize| Some(u32::from_str_radix(address.get(at..at + 8)?, 16).ok()?.to_ne_bytes());
    let address = if address.len() == 8 {
        IpAddr::V4(Ipv4Addr::from(four(0)?))
    } else {
        let parts = [four(0)?, four(8)?, four(16)?, four(24)?];
        IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(parts.concat()).ok()?))
    };
    Some((address, u16::from_str_radix(port, 16).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_socket_of_a_mac_is_read_and_a_connection_is_not() {
        // As the system gives them: port 8000 is 0x1F40.
        let port = i32::from_le_bytes([0x1F, 0x40, 0, 0]);
        let mut local = [0; 16];
        local[12..].copy_from_slice(&[127, 0, 0, 1]);
        let seen = |state, versions, address| {
            let found = of_mac(state, versions, port, address, 7)?;
            Some((found.address.to_string(), found.port, found.inode))
        };
        assert_eq!(seen(1, 1, local), Some(("127.0.0.1".into(), 8000, 7)));
        assert_eq!(seen(1, 1, [0; 16]), Some(("0.0.0.0".into(), 8000, 7)));
        assert_eq!(seen(1, 2, Ipv6Addr::LOCALHOST.octets()), Some(("::1".into(), 8000, 7)));
        assert_eq!(seen(1, 3, [0; 16]), Some(("::".into(), 8000, 7)), "it takes both kinds");
        assert_eq!(seen(4, 1, local), None);
    }

    const HEAD: &str =
        "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

    #[test]
    fn only_a_port_where_nothing_else_can_answer_is_a_way() {
        let way = |all: &[(&str, u64)], ours: &[u64]| {
            let sockets: Vec<_> = all
                .iter()
                .map(|(address, inode)| Socket { address: address.parse().unwrap(), port: 80, inode: *inode })
                .collect();
            let found = way_to(&sockets, 80, &ours.iter().copied().collect());
            assert_eq!(way_to(&sockets, 81, &ours.iter().copied().collect()), None);
            found.map(|way| (way.address.to_string(), way.socket))
        };
        assert_eq!(way(&[("0.0.0.0", 1)], &[1]), Some(("127.0.0.1:80".into(), 1)));
        assert_eq!(way(&[("::", 1)], &[1]), Some(("[::1]:80".into(), 1)));
        assert_eq!(way(&[("10.0.0.1", 1)], &[1]), Some(("10.0.0.1:80".into(), 1)));
        assert_eq!(way(&[("127.0.0.1", 9), ("::1", 1)], &[1]), Some(("[::1]:80".into(), 1)));
        assert_eq!(way(&[("0.0.0.0", 1), ("0.0.0.0", 2)], &[1, 2]), Some(("127.0.0.1:80".into(), 1)));
        for taken in [
            &[("127.0.0.1", 9)][..],
            &[("0.0.0.0", 1), ("127.0.0.1", 9)],
            &[("127.0.0.1", 1), ("::", 9)],
            &[("0.0.0.0", 1), ("0.0.0.0", 9)],
        ] {
            assert_eq!(way(taken, &[1]), None, "{taken:?}");
        }
    }

    #[test]
    fn sockets_that_listen_are_read_and_connections_are_not() {
        let line = |local: &str, state: &str, inode: u32| {
            format!(
                "   0: {local} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  1000        0 {inode} 1 0 100 0\n"
            )
        };
        let v4 = [
            HEAD,
            &line("0100007F:0BB8", "0A", 7),
            &line("00000000:0050", "0A", 8),
            &line("0100007F:0BB9", "01", 9),
        ];
        let found = listening(v4.concat().as_bytes()).unwrap();
        let seen: Vec<_> = found.iter().map(|one| (one.address.to_string(), one.port, one.inode)).collect();
        assert_eq!(seen, [("127.0.0.1".into(), 3000, 7), ("0.0.0.0".into(), 80, 8)]);

        let v6 = [
            HEAD,
            &line("00000000000000000000000001000000:0BB8", "0A", 7),
            &line("0000000000000000FFFF00000100007F:0050", "0A", 8),
        ];
        let found = listening(v6.concat().as_bytes()).unwrap();
        let seen: Vec<_> = found.iter().map(|one| one.address.to_string()).collect();
        assert_eq!(seen, ["::1", "::ffff:127.0.0.1"]);
    }
}
