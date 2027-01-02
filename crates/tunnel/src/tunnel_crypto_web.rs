//! The cryptography in a browser, where the usual one can't be built. It has no ML-KEM.

use std::time::Duration;

use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
pub(crate) use rustls::crypto::ring::sign::any_eddsa_type;
use rustls::crypto::{
    CryptoProvider, SupportedKxGroup,
    ring::{
        cipher_suite::{TLS13_AES_256_GCM_SHA384, TLS13_CHACHA20_POLY1305_SHA256},
        kx_group::X25519,
    },
};

pub(crate) const KEY_EXCHANGE: &[&dyn SupportedKxGroup] = &[X25519];

#[expect(
    deprecated,
    reason = "only because it has no ML-KEM, and nothing that has it can be built for browsers"
)]
pub(crate) fn default_provider() -> CryptoProvider {
    CryptoProvider {
        // Without the help of the processor, AES is several times slower.
        cipher_suites: vec![TLS13_CHACHA20_POLY1305_SHA256, TLS13_AES_256_GCM_SHA384],
        ..rustls::crypto::ring::default_provider()
    }
}

pub(crate) fn new_key() -> Option<Vec<u8>> {
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).ok()?;
    Some(key.as_ref().to_vec())
}

/// There is no clock here. The page ends the connection instead.
pub(crate) async fn within<T>(_: Duration, work: impl Future<Output = T>) -> Option<T> {
    Some(work.await)
}
