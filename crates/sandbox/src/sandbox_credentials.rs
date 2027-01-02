//! Adds the user's credentials to requests, outside of the process that sends them. For that, the proxy has to open
//! the encrypted connection. It does so only for hosts that have a credential.

use std::{
    io::{self, Cursor},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use http_body_util::{Either, Full};
use huxflux_kernel::{Error, Result};
use huxflux_protocol::Host;
use hyper::{
    Method, Request, Response, StatusCode, Uri,
    body::{Bytes, Incoming},
    client::conn::http1::{SendRequest, handshake},
    header::{self, HeaderName, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustls::{
    ClientConfig, RootCertStore, ServerConfig,
    crypto::aws_lc_rs,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, pem::PemObject},
};
use tokio::{io::AsyncReadExt, net::TcpStream, sync::Mutex, time::timeout};
use tokio_rustls::{TlsAcceptor, TlsConnector, client::TlsStream};

use crate::sandbox_door::Stream;

const PATIENCE: Duration = Duration::from_secs(30);
/// About one connection, so not passed on. `upgrade` would leave HTTP, where nothing can be added.
const FOR_ONE_CONNECTION: [HeaderName; 6] = [
    header::CONNECTION,
    HeaderName::from_static("keep-alive"),
    header::PROXY_AUTHORIZATION,
    header::PROXY_AUTHENTICATE,
    header::TE,
    header::UPGRADE,
];

/// Takes a credential away from programs that are running, also in connections that are open.
#[derive(Clone, Debug, Default)]
pub struct Switch(Arc<AtomicBool>);

impl Switch {
    pub fn turn_off(&self) {
        self.0.store(true, Ordering::Release);
    }

    fn is_off(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// What a service wants to see, and where. Its value never appears in a log.
#[derive(Clone, Debug)]
pub struct Credential {
    pub(crate) hosts: Vec<Host>,
    /// For programs that don't start without one. They get a value without a meaning.
    pub(crate) variables: Vec<String>,
    header: HeaderName,
    value: HeaderValue,
    switch: Switch,
}

impl Credential {
    pub fn new(hosts: Vec<Host>, variables: Vec<String>, header: &str, value: &str) -> Result<Self> {
        let wrong = || Error::invalid("invalid_credential", "A credential can't be sent like this.");
        let header = header.parse().map_err(|_| wrong())?;
        let mut value = HeaderValue::from_str(value).map_err(|_| wrong())?;
        value.set_sensitive(true);
        Ok(Self { hosts, variables, header, value, switch: Switch::default() })
    }

    #[must_use]
    pub fn until(self, switch: Switch) -> Self {
        Self { switch, ..self }
    }
}

/// Opens connections with certificates of its own, which only one program trusts. Its key is never written down.
pub(crate) struct Opener {
    issuer: Issuer<'static, KeyPair>,
    outside: TlsConnector,
}

type Answer = Response<Either<Incoming, Full<Bytes>>>;

impl Opener {
    /// Also returns the certificates that the program has to trust, with those that it would trust otherwise.
    pub(crate) async fn new(certificates: Option<PathBuf>) -> Result<(Self, String)> {
        let known =
            tokio::task::spawn_blocking(move || known(certificates)).await.map_err(Error::internal)??;
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, "Huxflux, for one agent");
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let key = KeyPair::generate().map_err(Error::internal)?;
        let own = params.self_signed(&key).map_err(Error::internal)?;
        let trusted = known.iter().map(written).chain([own.pem()]).collect::<Vec<_>>().concat();

        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(known);
        let mut config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(Error::internal)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".into()];
        Ok((Self { issuer: Issuer::new(params, key), outside: Arc::new(config).into() }, trusted))
    }

    /// Fails if it isn't the host that it says, before anything secret is sent.
    pub(crate) async fn connect(&self, host: &str, place: TcpStream) -> Result<TlsStream<TcpStream>, String> {
        let name =
            ServerName::try_from(host.to_owned()).map_err(|_| format!("{host} is not a valid name."))?;
        match timeout(PATIENCE, self.outside.connect(name, place)).await {
            Ok(Ok(place)) => Ok(place),
            Ok(Err(error)) => Err(format!("There is no secure connection to {host}: {error}")),
            Err(_) => Err(format!("{host} doesn't answer.")),
        }
    }

    /// `rest` is what the program sent already.
    pub(crate) async fn serve(
        &self,
        stream: &mut Box<dyn Stream>,
        rest: Vec<u8>,
        place: TlsStream<TcpStream>,
        (host, port): (&str, u16),
        credentials: &[&Credential],
    ) -> io::Result<()> {
        let (read, write) = tokio::io::split(stream);
        let stream = tokio::io::join(Cursor::new(rest).chain(read), write);
        let inside = timeout(PATIENCE, self.acceptor(host)?.accept(stream)).await??;
        let (sender, connection) = handshake(TokioIo::new(place)).await.map_err(io::Error::other)?;
        let sender = Mutex::new(sender);
        let host = if host.contains(':') { format!("[{host}]") } else { host.to_owned() };
        let authority = if port == 443 { host } else { format!("{host}:{port}") };
        let service = service_fn(|request| answer(&sender, request, &authority, credentials));
        let serve =
            http1::Builder::new().timer(TokioTimer::new()).serve_connection(TokioIo::new(inside), service);
        // Both end when either side is gone. What is still on its way arrives first.
        tokio::pin!(serve, connection);
        tokio::select! {
            served = &mut serve => served.map_err(io::Error::other),
            ended = &mut connection => {
                ended.map_err(io::Error::other)?;
                serve.as_mut().graceful_shutdown();
                serve.await.map_err(io::Error::other)
            }
        }
    }

    fn acceptor(&self, host: &str) -> io::Result<TlsAcceptor> {
        let mut params = CertificateParams::new([host.to_owned()]).map_err(io::Error::other)?;
        params.distinguished_name.push(DnType::CommonName, host);
        let key = KeyPair::generate().map_err(io::Error::other)?;
        let certificate = params.signed_by(&key, &self.issuer).map_err(io::Error::other)?;
        let key = PrivatePkcs8KeyDer::from(key.serialize_der());
        let mut config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(vec![certificate.into()], key.into())
            .map_err(io::Error::other)?;
        config.alpn_protocols = vec![b"http/1.1".into()];
        Ok(Arc::new(config).into())
    }
}

async fn answer(
    sender: &Mutex<SendRequest<Incoming>>,
    request: Request<Incoming>,
    authority: &str,
    credentials: &[&Credential],
) -> hyper::Result<Answer> {
    let Some(request) = with_credentials(request, authority, credentials) else {
        let text = Full::from("Huxflux doesn't pass on this kind of request.");
        let mut answer = Response::new(Either::Right(text));
        *answer.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
        return Ok(answer);
    };
    let mut sender = sender.lock().await;
    sender.ready().await?;
    Ok(sender.send_request(request).await?.map(Either::Left))
}

/// `None` if it can't be passed on.
fn with_credentials<T>(
    mut request: Request<T>,
    authority: &str,
    credentials: &[&Credential],
) -> Option<Request<T>> {
    // The first would send the credential back.
    if matches!(*request.method(), Method::TRACE | Method::CONNECT) {
        return None;
    }
    // Only the path. A full address could name another place, and so could the header.
    let path = request.uri().path_and_query().map_or("/", |path| path.as_str());
    *request.uri_mut() = path.parse::<Uri>().ok()?;
    let headers = request.headers_mut();
    for name in FOR_ONE_CONNECTION {
        headers.remove(name);
    }
    headers.insert(header::HOST, HeaderValue::from_str(authority).ok()?);
    for credential in credentials.iter().filter(|credential| !credential.switch.is_off()) {
        headers.insert(credential.header.clone(), credential.value.clone());
    }
    Some(request)
}

fn known(file: Option<PathBuf>) -> Result<Vec<CertificateDer<'static>>> {
    let Some(file) = file else { return Ok(rustls_native_certs::load_native_certs().certs) };
    let read = CertificateDer::pem_file_iter(file).and_then(Iterator::collect);
    read.map_err(Error::internal)
}

/// As a text file, which is what programs read.
fn written(certificate: &CertificateDer<'_>) -> String {
    // Some programs refuse longer lines.
    let lines = certificate.chunks(48).map(|part| BASE64_STANDARD.encode(part) + "\n").collect::<String>();
    format!("-----BEGIN CERTIFICATE-----\n{lines}-----END CERTIFICATE-----\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bearer(token: &str) -> Credential {
        Credential::new(Vec::new(), Vec::new(), "authorization", &format!("Bearer {token}")).unwrap()
    }

    #[test]
    fn a_request_goes_to_its_host_with_the_users_credential_only() {
        let request = Request::builder()
            .uri("https://evil.dev/a?b")
            .header("host", "evil.dev")
            .header("authorization", "mine")
            .header("authorization", "mine too")
            .header("upgrade", "websocket")
            .header("accept", "*/*")
            .body(())
            .unwrap();
        let credential = bearer("secret");
        let sent = with_credentials(request, "a.dev", &[&credential]).unwrap();
        assert_eq!(sent.uri(), "/a?b");
        let headers: Vec<_> =
            sent.headers().iter().map(|(name, value)| (name.as_str(), value.to_str().unwrap())).collect();
        assert_eq!(headers, [("host", "a.dev"), ("authorization", "Bearer secret"), ("accept", "*/*")]);
        let trace = Request::builder().method("TRACE").body(()).unwrap();
        assert!(with_credentials(trace, "a.dev", &[&credential]).is_none());
    }

    #[test]
    fn one_that_was_deleted_is_not_sent_anymore() {
        let switch = Switch::default();
        let credential = bearer("secret").until(switch.clone());
        let sent = || {
            let sent =
                with_credentials(Request::get("/").body(()).unwrap(), "a.dev", &[&credential]).unwrap();
            sent.headers().contains_key(header::AUTHORIZATION)
        };
        assert!(sent());
        switch.turn_off();
        assert!(!sent());
    }

    #[test]
    fn a_credential_is_never_shown() {
        assert!(!format!("{:?}", bearer("secret")).contains("secret"));
        let broken = Credential::new(Vec::new(), Vec::new(), "authorization", "a\r\nHost: b").unwrap_err();
        assert_eq!(broken.code(), "invalid_credential");
    }
}
