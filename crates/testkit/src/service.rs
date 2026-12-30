//! A service on the internet, as far as a test can have one.

use std::sync::{Arc, Mutex};

use huxflux_kernel::Token;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::{ServerConfig, crypto::aws_lc_rs, pki_types::PrivatePkcs8KeyDer};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_rustls::TlsAcceptor;

/// A service with an encrypted connection, that remembers what it was asked.
pub struct Service {
    /// Random, so that it is only found where someone put it.
    pub token: String,
    port: u16,
    heard: Arc<Mutex<Vec<String>>>,
    /// What has to be trusted to reach it.
    pub certificate: String,
}

impl Service {
    pub async fn start() -> Self {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        // Otherwise it is called the same as the one below, which then looks as if it had signed itself.
        params.distinguished_name.push(DnType::CommonName, "Test");
        let key = KeyPair::generate().unwrap();
        let certificate = params.self_signed(&key).unwrap().pem();
        let issuer = Issuer::new(params, key);
        let key = KeyPair::generate().unwrap();
        let own = CertificateParams::new(["localhost".to_owned()]).unwrap().signed_by(&key, &issuer).unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![own.into()], PrivatePkcs8KeyDer::from(key.serialize_der()).into())
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let token = Token::generate("user").unwrap().reveal().to_owned();
        let service = Self { token, port, heard: Arc::clone(&heard), certificate };
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let Ok(mut stream) = acceptor.accept(stream).await else { continue };
                let mut request = vec![0; 4096];
                while let Ok(size @ 1..) = stream.read(&mut request).await {
                    let text = String::from_utf8_lossy(request.get(..size).unwrap()).into_owned();
                    heard.lock().unwrap().push(text);
                    let answer = "HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nreached\n";
                    if stream.write_all(answer.as_bytes()).await.is_err() {
                        break;
                    }
                }
            }
        });
        service
    }

    pub fn heard(&self) -> Vec<String> {
        self.heard.lock().unwrap().clone()
    }

    pub fn host(&self) -> String {
        format!("localhost:{}", self.port)
    }
}
