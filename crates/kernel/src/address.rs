use std::net::IpAddr;

use url::Url;

pub fn is_this_computer(address: &Url) -> bool {
    let host = address.host_str().unwrap_or_default().trim_matches(['[', ']']);
    host == "localhost" || host.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}

/// Nobody on the way can read what is sent there.
pub fn is_protected(address: &Url) -> bool {
    address.scheme() == "https" || (address.scheme() == "http" && is_this_computer(address))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
