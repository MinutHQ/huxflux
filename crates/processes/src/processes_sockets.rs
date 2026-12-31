//! The list of listening sockets, as Linux writes it.

use std::{
    io::{self, BufRead},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Socket {
    pub(crate) address: IpAddr,
    pub(crate) port: u16,
    pub(crate) inode: u64,
}

const LISTENING: &str = "0A";

/// Those that listen come first, so a computer with many connections costs no more to read.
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

    const HEAD: &str =
        "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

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
