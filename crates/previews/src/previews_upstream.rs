//! Connections to one server, with the encryption that it wants.

use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
    time::Duration,
};

use axum::http::Uri;
use futures_util::future::BoxFuture;
use huxflux_kernel::{MachineId, Result};
use huxflux_protocol::ConnectServer;
use hyper::rt::ReadBufCursor;
use hyper_util::{
    client::legacy::connect::{Connected, Connection},
    rt::TokioIo,
};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, aws_lc_rs},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::previews_servers::{Servers, Stream};

/// A server without encryption can wait for more instead of refusing.
const HANDSHAKE: Duration = Duration::from_secs(2);

/// Makes connections to one server, and finds out whether it wants encryption.
#[derive(Clone)]
pub(crate) struct Upstream(Arc<Inner>);

struct Inner {
    servers: Arc<dyn Servers>,
    machine: MachineId,
    server: ConnectServer,
    tls: TlsConnector,
    /// `None` until a connection has shown it, and again after one failed. A server can come back with another way.
    has_tls: Mutex<Option<bool>>,
}

impl Upstream {
    pub(crate) fn new(servers: Arc<dyn Servers>, machine: MachineId, server: ConnectServer) -> Result<Self> {
        let provider = Arc::new(aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .map_err(huxflux_kernel::Error::internal)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
            .with_no_client_auth();
        Ok(Self(Arc::new(Inner {
            servers,
            machine,
            server,
            tls: TlsConnector::from(Arc::new(config)),
            has_tls: Mutex::default(),
        })))
    }

    pub(crate) fn has_tls(&self) -> bool {
        self.known().unwrap_or_default()
    }

    /// The server answered badly or not at all, so the next connection finds out again.
    pub(crate) fn failed(&self) {
        *self.0.has_tls.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Finds out how the server wants to be spoken to, if that isn't known.
    pub(crate) async fn learn(&self) -> io::Result<()> {
        if self.known().is_none() {
            self.connect().await?;
        }
        Ok(())
    }

    fn known(&self) -> Option<bool> {
        *self.0.has_tls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn connect(&self) -> io::Result<Box<dyn Stream>> {
        let Inner { servers, machine, server, has_tls, .. } = &*self.0;
        let stream = servers.connect(*machine, server).await.map_err(|error| refused(&error))?;
        let known = self.known();
        if known == Some(false) {
            return Ok(stream);
        }
        let name = ServerName::try_from("localhost").map_err(io::Error::other)?;
        let encrypted = self.0.tls.connect(name, stream);
        let encrypted = timeout(HANDSHAKE, encrypted).await.ok().and_then(std::result::Result::ok);
        *has_tls.lock().unwrap_or_else(PoisonError::into_inner) = Some(encrypted.is_some());
        match encrypted {
            Some(stream) => Ok(Box::new(stream)),
            None => servers.connect(*machine, server).await.map_err(|error| refused(&error)),
        }
    }
}

impl tower_service::Service<Uri> for Upstream {
    type Response = Wire;
    type Error = io::Error;
    type Future = BoxFuture<'static, io::Result<Wire>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Uri) -> Self::Future {
        let upstream = self.clone();
        Box::pin(async move { Ok(Wire(TokioIo::new(upstream.connect().await?))) })
    }
}

fn refused(error: &huxflux_kernel::Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub(crate) struct Wire(TokioIo<Box<dyn Stream>>);

impl Connection for Wire {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

impl hyper::rt::Read for Wire {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(context, buffer)
    }
}

impl hyper::rt::Write for Wire {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(context)
    }
}

/// Servers for development sign their own. Its machine has proved already that it is the right one.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
