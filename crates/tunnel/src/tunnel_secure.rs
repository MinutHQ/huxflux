//! TLS 1.3 where both sides show a key instead of a certificate. All cryptography is `rustls`.
//!
//! What is ours are the two decisions below: which key an app accepts, and that a hub learns the app's key.

use std::{sync::Arc, time::Duration};

use huxflux_kernel::{Error, ErrorKind, Result};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, PeerMisbehaved, ServerConfig,
    SignatureScheme,
    client::{
        AlwaysResolvesClientRawPublicKeys, Resumption,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{CryptoProvider, aws_lc_rs, verify_tls13_signature_with_raw_key},
    pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime},
    server::{
        AlwaysResolvesServerRawPublicKeys,
        danger::{ClientCertVerified, ClientCertVerifier},
    },
    version::TLS13,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

use crate::tunnel_identity::{Identity, PublicKey};

pub type Secured<S> = TlsStream<S>;

/// Both sides must name the same one, so that a later version can't be mistaken for this one.
const PROTOCOL: &[u8] = b"huxflux/1";
const PATIENCE: Duration = Duration::from_secs(10);

/// As the app. Fails unless the other side has the private key that belongs to `hub`.
pub async fn connect<S>(io: S, own: &Identity, hub: PublicKey) -> Result<Secured<S>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let config = ClientConfig::builder_with_provider(provider()).with_protocol_versions(&[&TLS13]);
    let key = Arc::new(AlwaysResolvesClientRawPublicKeys::new(Arc::clone(&own.key)));
    let mut config = config
        .map_err(Error::internal)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Only(hub)))
        .with_client_cert_resolver(key);
    config.alpn_protocols = vec![PROTOCOL.to_vec()];
    // Every connection proves again who it is.
    config.resumption = Resumption::disabled();
    config.enable_sni = false;
    // Needed by the interface, and never sent.
    let name = ServerName::try_from("hub.invalid").map_err(Error::internal)?;
    let stream = finish(TlsConnector::from(Arc::new(config)).connect(name, io)).await?;
    same_protocol(stream.get_ref().1.alpn_protocol())?;
    Ok(stream.into())
}

/// As the hub. Returns who the app is, which says nothing about what it may do.
pub async fn accept<S>(io: S, own: &Identity) -> Result<(Secured<S>, PublicKey)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let config = ServerConfig::builder_with_provider(provider()).with_protocol_versions(&[&TLS13]);
    let key = Arc::new(AlwaysResolvesServerRawPublicKeys::new(Arc::clone(&own.key)));
    let mut config =
        config.map_err(Error::internal)?.with_client_cert_verifier(Arc::new(AnyApp)).with_cert_resolver(key);
    config.alpn_protocols = vec![PROTOCOL.to_vec()];
    config.send_tls13_tickets = 0;
    let stream = finish(TlsAcceptor::from(Arc::new(config)).accept(io)).await?;
    let connection = stream.get_ref().1;
    same_protocol(connection.alpn_protocol())?;
    let key = connection.peer_certificates().and_then(|keys| PublicKey::from_der(keys.first()?));
    let key = key.ok_or_else(|| untrusted("The other side didn't say who it is."))?;
    Ok((stream.into(), key))
}

async fn finish<T>(handshake: impl Future<Output = std::io::Result<T>>) -> Result<T> {
    let result = timeout(PATIENCE, handshake).await;
    let result = result.map_err(|_| untrusted("The other side didn't answer in time."))?;
    result.map_err(|error| untrusted(&format!("There is no secure connection: {error}.")))
}

fn same_protocol(chosen: Option<&[u8]>) -> Result<()> {
    if chosen == Some(PROTOCOL) { Ok(()) } else { Err(untrusted("The other side has another version.")) }
}

fn untrusted(message: &str) -> Error {
    Error::new(ErrorKind::Unauthenticated, "not_secure", message)
}

fn provider() -> Arc<CryptoProvider> {
    let mut provider = aws_lc_rs::default_provider();
    // The first one also protects what is recorded today from quantum computers later.
    provider.kx_groups = vec![aws_lc_rs::kx_group::X25519MLKEM768, aws_lc_rs::kx_group::X25519];
    Arc::new(provider)
}

/// Accepts one hub and nothing else.
#[derive(Debug)]
struct Only(PublicKey);

/// Accepts every app that has the private key for the key it shows.
#[derive(Debug)]
struct AnyApp;

fn check_signature(
    message: &[u8],
    key: &CertificateDer<'_>,
    signature: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, rustls::Error> {
    let key = SubjectPublicKeyInfoDer::from(key.as_ref());
    let known = aws_lc_rs::default_provider().signature_verification_algorithms;
    verify_tls13_signature_with_raw_key(message, &key, signature, &known)
}

/// Never called, because only TLS 1.3 is allowed.
fn refuse_older() -> Result<HandshakeSignatureValid, rustls::Error> {
    Err(PeerMisbehaved::SignedHandshakeWithUnadvertisedSigScheme.into())
}

impl ServerCertVerifier for Only {
    fn verify_server_cert(
        &self,
        key: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if PublicKey::from_der(key) == Some(self.0) {
            return Ok(ServerCertVerified::assertion());
        }
        Err(CertificateError::ApplicationVerificationFailure.into())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        refuse_older()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        key: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        check_signature(message, key, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

impl ClientCertVerifier for AnyApp {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        key: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        // Any other kind of key has no form that the hub could look up.
        PublicKey::from_der(key).ok_or(CertificateError::BadEncoding)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        refuse_older()
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        key: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        check_signature(message, key, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use rustls::sign::CertifiedKey;
    use tokio::io::duplex;

    use super::*;

    fn identity() -> Identity {
        Identity::new(&Identity::generate().unwrap()).unwrap()
    }

    /// Shows the public key of `victim`, which is no secret, and signs with its own.
    fn thief(victim: &Identity) -> Identity {
        let own = identity();
        let key = CertifiedKey::new(victim.key.cert.clone(), Arc::clone(&own.key.key));
        Identity { key: Arc::new(key), ..own }
    }

    #[tokio::test]
    async fn knowing_a_public_key_is_not_enough_to_be_its_owner() {
        let (app, hub) = (identity(), identity());
        for (app, answers, real) in
            [(&app, &hub, true), (&thief(&app), &hub, false), (&app, &thief(&hub), false)]
        {
            let (near, far) = duplex(64 * 1024);
            let (connected, accepted) = tokio::join!(connect(near, app, hub.public()), accept(far, answers));
            assert_eq!(connected.is_ok() && accepted.is_ok(), real);
            // The app finishes first, so only the hub can notice a wrong app.
            assert!(real || accepted.is_err());
        }
    }
}
