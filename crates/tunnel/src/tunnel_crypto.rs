//! Which cryptography is used. Browsers have [another one](../tunnel_crypto_web.rs).

use std::time::Duration;

use aws_lc_rs::signature::Ed25519KeyPair;
pub(crate) use rustls::crypto::aws_lc_rs::{default_provider, sign::any_eddsa_type};
use rustls::crypto::{
    SupportedKxGroup,
    aws_lc_rs::kx_group::{X25519, X25519MLKEM768},
};
use tokio::time::timeout;

/// The first one also protects what is recorded today from quantum computers later.
pub(crate) const KEY_EXCHANGE: &[&dyn SupportedKxGroup] = &[X25519MLKEM768, X25519];

pub(crate) fn new_key() -> Option<Vec<u8>> {
    let key = Ed25519KeyPair::generate().and_then(|key| key.to_pkcs8()).ok()?;
    Some(key.as_ref().to_vec())
}

/// `None` if it takes longer.
pub(crate) async fn within<T>(time: Duration, work: impl Future<Output = T>) -> Option<T> {
    timeout(time, work).await.ok()
}
