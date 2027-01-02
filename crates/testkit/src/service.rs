//! A service on the internet, as far as a test can have one.

use std::sync::{Arc, Mutex};

use axum::serve::Listener;
use huxflux_kernel::Token;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::SecurePort;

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
        let mut secure = SecurePort::open().await;
        let (port, certificate) = (secure.port(), secure.certificate.clone());
        let heard = Arc::new(Mutex::new(Vec::new()));
        let token = Token::generate("user").unwrap().reveal().to_owned();
        let service = Self { token, port, heard: Arc::clone(&heard), certificate };
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = secure.accept().await;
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
