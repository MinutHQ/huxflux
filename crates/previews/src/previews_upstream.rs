//! The way to the server, through the connection that its machine has to the hub.

use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
    time::Duration,
};

use axum::http::Uri;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::future::BoxFuture;
use huxflux_kernel::{MachineId, Result};
use huxflux_machines::Live;
use huxflux_protocol::{
    CLOSE_STREAM, CONNECT_SERVER, ConnectServer, FIND_SERVER, FindServer, FoundServer, LARGEST_PART,
    READ_STREAM, READ_WAIT_MS, ServerStream, StreamPart, WRITE_STREAM, WriteStream,
};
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
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, duplex, split},
    select,
    time::timeout,
};
use tokio_rustls::TlsConnector;

/// For what a machine answers at once.
const PATIENCE: Duration = Duration::from_secs(15);
const READ_PATIENCE: Duration = Duration::from_millis(READ_WAIT_MS + 15_000);
/// A server that takes nothing for so long hangs.
const WRITE_PATIENCE: Duration = Duration::from_mins(2);
/// A server without encryption can wait for more instead of refusing.
const HANDSHAKE: Duration = Duration::from_secs(2);

pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// Where servers are found. Whoever has them proves for each connection that it is still one of the same starter.
#[async_trait::async_trait]
pub trait Servers: Send + Sync {
    async fn find(&self, machine: MachineId, wanted: FindServer) -> Result<FoundServer>;
    async fn connect(&self, machine: MachineId, wanted: &ConnectServer) -> Result<Box<dyn Stream>>;
}

pub struct OnMachines(pub Live);

#[async_trait::async_trait]
impl Servers for OnMachines {
    async fn find(&self, machine: MachineId, wanted: FindServer) -> Result<FoundServer> {
        self.0.ask(machine, FIND_SERVER, &wanted, PATIENCE).await
    }

    async fn connect(&self, machine: MachineId, wanted: &ConnectServer) -> Result<Box<dyn Stream>> {
        let ServerStream { stream } = self.0.ask(machine, CONNECT_SERVER, wanted, PATIENCE).await?;
        let (near, far) = duplex(LARGEST_PART);
        tokio::spawn(carry(self.0.clone(), machine, stream, far));
        Ok(Box::new(near))
    }
}

/// Ends when either side does. Nothing piles up: the next part is asked for once there is room.
async fn carry(live: Live, machine: MachineId, stream: u64, io: DuplexStream) {
    let (mut from_browser, mut to_browser) = split(io);
    let place = ServerStream { stream };
    let reads = async {
        loop {
            let part = live.ask::<StreamPart>(machine, READ_STREAM, &place, READ_PATIENCE).await.ok()?;
            to_browser.write_all(&STANDARD.decode(part.base64).ok()?).await.ok()?;
            if part.end {
                return Some(());
            }
        }
    };
    let writes = async {
        let mut buffer = vec![0; LARGEST_PART];
        loop {
            let length = from_browser.read(&mut buffer).await.ok().filter(|length| *length > 0)?;
            let part = WriteStream { stream, base64: STANDARD.encode(buffer.get(..length)?) };
            live.ask::<()>(machine, WRITE_STREAM, &part, WRITE_PATIENCE).await.ok()?;
        }
    };
    select! {
        _ = reads => {}
        None::<()> = writes => {}
    }
    // Fails if the machine is gone, and then the stream is too.
    live.ask::<()>(machine, CLOSE_STREAM, &place, PATIENCE).await.ok();
}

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
