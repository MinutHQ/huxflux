//! Speaks just enough SMTP to take an email, and writes down what it heard.

use std::sync::{Arc, Mutex};

use huxflux_testkit::SecurePort;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub(crate) struct MailServer {
    pub(crate) port: u16,
    pub(crate) certificate: String,
    heard: Arc<Mutex<Vec<String>>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Encrypted,
    AsksFirst,
    /// Someone in between could make it look like this.
    CannotEncrypt,
}

impl MailServer {
    /// `answer` is what it says to the password.
    pub(crate) async fn start(kind: Kind, answer: &'static str) -> Self {
        let port = SecurePort::open().await;
        let heard = Arc::new(Mutex::default());
        let server =
            Self { port: port.port(), certificate: port.certificate.clone(), heard: Arc::clone(&heard) };
        tokio::spawn(async move {
            loop {
                let mut plain = port.open_connection().await;
                if kind != Kind::Encrypted {
                    plain.write_all(b"220 hello\r\n").await.unwrap();
                    let can = if kind == Kind::AsksFirst { "STARTTLS" } else { "AUTH PLAIN LOGIN" };
                    if !talk(&mut plain, can, answer, &heard).await {
                        continue;
                    }
                }
                let Ok(mut stream) = port.encrypt(plain).await else { continue };
                if kind == Kind::Encrypted {
                    stream.write_all(b"220 hello\r\n").await.unwrap();
                }
                talk(&mut stream, "AUTH PLAIN LOGIN", answer, &heard).await;
            }
        });
        server
    }

    pub(crate) fn heard(&self) -> String {
        self.heard.lock().unwrap().join("\n")
    }
}

/// Returns true if it is time to encrypt.
async fn talk(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    can: &str,
    answer: &str,
    heard: &Mutex<Vec<String>>,
) -> bool {
    let mut stream = BufReader::new(stream);
    let (mut line, mut is_mail) = (String::new(), false);
    while matches!(stream.read_line(&mut line).await, Ok(1..)) {
        let said = std::mem::take(&mut line).trim_end().to_owned();
        heard.lock().unwrap().push(said.clone());
        let word = said.split(' ').next().unwrap();
        let reply = match word {
            "." if is_mail => "250 taken".to_owned(),
            _ if is_mail => continue,
            "EHLO" => format!("250-mail\r\n250 {can}"),
            "STARTTLS" => "220 go on".into(),
            "AUTH" => answer.into(),
            "DATA" => "354 go on".into(),
            "QUIT" => "221 bye".into(),
            _ => "250 fine".into(),
        };
        is_mail = word == "DATA";
        if stream.write_all(format!("{reply}\r\n").as_bytes()).await.is_err() || word == "QUIT" {
            return false;
        }
        if word == "STARTTLS" {
            return true;
        }
    }
    false
}
