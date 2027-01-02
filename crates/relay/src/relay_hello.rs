//! The start of a TLS connection, as far as the relay reads it: only the name that every client sends in the open.

use std::time::Duration;

use rustls::server::Acceptor;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    time::timeout,
};

/// The whole start has to be there by then.
pub(crate) const TO_START: Duration = Duration::from_secs(5);
/// Usual ones have less than 2 KB.
const LARGEST: usize = 16 * 1024;

#[derive(Debug)]
pub(crate) struct Hello {
    /// With encrypted names (ECH), this is the one that is not encrypted.
    pub(crate) name: Option<String>,
    /// Everything that was read, to pass on unchanged.
    pub(crate) bytes: Vec<u8>,
}

/// `None` if it is not TLS, or too slow or too long.
pub(crate) async fn read_hello(io: &mut (impl AsyncRead + Unpin)) -> Option<Hello> {
    timeout(TO_START, read(io)).await.ok()?
}

async fn read(io: &mut (impl AsyncRead + Unpin)) -> Option<Hello> {
    let (mut acceptor, mut bytes, mut part) = (Acceptor::default(), Vec::new(), [0; 2048]);
    loop {
        let size = io.read(&mut part).await.ok().filter(|size| *size > 0)?;
        let mut new = part.get(..size)?;
        bytes.extend_from_slice(new);
        if bytes.len() > LARGEST {
            return None;
        }
        while !new.is_empty() {
            acceptor.read_tls(&mut new).ok()?;
            if let Some(accepted) = acceptor.accept().ok()? {
                let name = accepted.client_hello().server_name().map(ToOwned::to_owned);
                return Some(Hello { name, bytes });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustls::{
        ClientConfig, ClientConnection, RootCertStore,
        client::{EchConfig, EchMode},
        crypto::aws_lc_rs::{default_provider, hpke::ALL_SUPPORTED_SUITES},
        pki_types::EchConfigListBytes,
        version::TLS13,
    };
    use tokio::{
        io::{AsyncWriteExt, duplex},
        time::Instant,
    };

    use super::*;

    fn client(name: &'static str, ech: Option<EchMode>) -> Vec<u8> {
        let config = ClientConfig::builder_with_provider(Arc::new(default_provider()));
        let config = match ech {
            Some(ech) => config.with_ech(ech).unwrap(),
            None => config.with_protocol_versions(&[&TLS13]).unwrap(),
        };
        let config = config.with_root_certificates(RootCertStore::empty()).with_no_client_auth();
        let mut client = ClientConnection::new(Arc::new(config), name.try_into().unwrap()).unwrap();
        let mut bytes = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut bytes).unwrap();
        }
        bytes
    }

    /// As it would be in DNS, with this name for everybody to see.
    fn ech(public_name: &str) -> EchMode {
        // X25519 with HKDF-SHA256, and AES-128-GCM.
        let mut content = [&[7, 0, 0x20, 0, 32][..], &[9; 32], &[0, 4, 0, 1, 0, 1, 64]].concat();
        content.push(u8::try_from(public_name.len()).unwrap());
        content.extend_from_slice(public_name.as_bytes());
        content.extend_from_slice(&[0, 0]);
        let length = |content: &[u8]| u16::try_from(content.len()).unwrap().to_be_bytes();
        let entry = [&[0xfe, 0x0d][..], &length(&content), &content].concat();
        let list = [&length(&entry)[..], &entry].concat();
        EchConfig::new(EchConfigListBytes::from(list), ALL_SUPPORTED_SUITES).unwrap().into()
    }

    async fn read_from(parts: &[&[u8]]) -> Option<Hello> {
        let (mut near, mut far) = duplex(64 * 1024);
        let sending = async {
            for part in parts {
                far.write_all(part).await.ok();
                far.flush().await.ok();
            }
            std::future::pending::<()>().await;
        };
        tokio::select! { hello = read_hello(&mut near) => hello, () = sending => None }
    }

    #[tokio::test]
    async fn the_name_is_read_and_everything_is_kept() {
        let sent = client("one.hubs.example.com", None);
        let hello = read_from(&[&sent]).await.unwrap();
        assert_eq!((hello.name.as_deref(), &hello.bytes), (Some("one.hubs.example.com"), &sent));
        let slowly: Vec<&[u8]> = sent.chunks(1).collect();
        assert_eq!(read_from(&slowly).await.unwrap().bytes, sent);
        let without = read_from(&[&client("127.0.0.1", None)]).await.unwrap();
        assert_eq!(without.name, None);
    }

    #[tokio::test]
    async fn of_an_encrypted_name_only_the_open_one_is_seen() {
        let sent = client("secret.example.com", Some(ech("one.hubs.example.com")));
        assert!(!sent.windows(6).any(|part| part == b"secret"));
        assert_eq!(read_from(&[&sent]).await.unwrap().name.as_deref(), Some("one.hubs.example.com"));
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_not_tls_or_never_ends_is_dropped() {
        assert!(read_from(&[b"GET / HTTP/1.1\r\nhost: one.hubs.example.com\r\n\r\n"]).await.is_none());
        assert!(read_from(&[&[0; 100]]).await.is_none());
        let started = Instant::now();
        // It says that 60,000 bytes follow, in records of 4,000.
        let first = [&[22, 3, 1, 0x0f, 0xa0, 1, 0, 0xea, 0x60][..], &[3; 3996]].concat();
        let next = [&[22, 3, 1, 0x0f, 0xa0][..], &[3; 4000]].concat();
        assert!(read_from(&[&first, &next, &next, &next, &next, &next]).await.is_none());
        assert_eq!(started.elapsed(), Duration::ZERO, "too long is noticed at once");
        let sent = client("one.hubs.example.com", None);
        assert!(read_from(&[sent.get(..sent.len() - 1).unwrap()]).await.is_none());
        assert_eq!(started.elapsed(), TO_START);
    }
}
