//! The only way out of a restricted process: a proxy that runs outside of it and decides what may be reached.

use std::{io, sync::Arc, time::Duration};

use huxflux_protocol::plain_name;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy_bidirectional},
    net::{TcpStream, lookup_host},
    time::timeout,
};
use url::Url;

use crate::{
    sandbox_back::{Localhost, is_localhost},
    sandbox_credentials::Opener,
    sandbox_door::{Answers, Stream},
    sandbox_outlet::Trial,
    sandbox_rules::{Rules, Verdict},
};

const LONGEST_HEAD: usize = 64 * 1024;
const CONNECTED: &[u8] = b"HTTP/1.1 200 Connection established\r\n\r\n";
const PATIENCE: Duration = Duration::from_secs(30);
/// Meant for this connection and not for the place it leads to.
const OURS: [&str; 5] = ["connection", "host", "keep-alive", "proxy-authorization", "proxy-connection"];

pub(crate) struct Proxy {
    pub(crate) rules: Rules,
    /// Missing if there are no credentials.
    pub(crate) opener: Option<Opener>,
    /// Missing where the system makes sure that there is no other way.
    pub(crate) trial: Option<Arc<Trial>>,
}

#[derive(Debug, PartialEq, Eq)]
struct Asked {
    host: String,
    port: u16,
    /// What to send there first. `None` for a tunnel, whose content nobody here can read.
    head: Option<String>,
}

impl Answers for Proxy {
    async fn answer(self: Arc<Self>, mut stream: Box<dyn Stream>) {
        // Fails if either side is gone, and then nobody waits for an explanation.
        self.serve(&mut stream).await.ok();
    }
}

impl Proxy {
    async fn serve(&self, stream: &mut Box<dyn Stream>) -> io::Result<()> {
        let Ok(read) = timeout(PATIENCE, read_head(stream)).await else { return Ok(()) };
        let Some((head, rest)) = read? else { return Ok(()) };
        let Some(asked) = understood(&head) else {
            return refuse(stream, "400 Bad Request", "Huxflux doesn't understand this request.").await;
        };
        if let Some(trial) = &self.trial
            && trial.is(&asked.host, asked.head.as_deref())
        {
            return refuse(stream, "200 OK", "").await;
        }
        if let Some(localhost) = &self.rules.localhost
            && is_localhost(&asked.host)
        {
            let localhost = localhost.borrow().clone();
            // The hub has the same port under every name of this computer.
            let is_hub = matches!(localhost, Localhost::Here(_)) && self.rules.is_hubs_port(asked.port);
            let place = if is_hub { Localhost::Closed } else { localhost }.connect(asked.port).await;
            return match place {
                Ok(place) => pass_on(stream, place, &asked, &rest).await,
                Err((status, why)) => refuse(stream, status, &why).await,
            };
        }
        let credentials = self.rules.credentials_for(&asked.host, asked.port);
        let place = match self.connect(&asked.host, asked.port).await {
            Ok(place) => place,
            Err((status, why)) => return refuse(stream, status, &why).await,
        };
        if let (None, Some(opener), false) = (&asked.head, &self.opener, credentials.is_empty()) {
            return match opener.connect(&asked.host, place).await {
                Ok(place) => {
                    stream.write_all(CONNECTED).await?;
                    opener.serve(stream, rest, place, (&asked.host, asked.port), &credentials).await
                }
                Err(why) => refuse(stream, "502 Bad Gateway", &why).await,
            };
        }
        pass_on(stream, place, &asked, &rest).await
    }

    async fn connect(&self, host: &str, port: u16) -> Result<TcpStream, (&'static str, String)> {
        let refused = || {
            let text = format!("{host}:{port} is not allowed. The user can add it to this agent's access.");
            ("403 Forbidden", text)
        };
        let gone = |why: &str| ("502 Bad Gateway", format!("{host}:{port} {why}"));
        let verdict = self.rules.verdict(host, port);
        if verdict == Verdict::Refused {
            return Err(refused());
        }
        let found = timeout(PATIENCE, lookup_host((host, port))).await;
        let found: Vec<_> = found
            .map_err(|_| gone("can't be found now."))?
            .map_err(|_| gone("can't be found."))?
            .filter(|address| self.rules.may_connect(verdict, address.ip(), port))
            .collect();
        if found.is_empty() {
            return Err(refused());
        }
        // The addresses that were checked. Looking the name up again could give others.
        match timeout(PATIENCE, TcpStream::connect(found.as_slice())).await {
            Ok(Ok(place)) => Ok(place),
            Ok(Err(error)) => Err(gone(&format!("can't be reached: {error}"))),
            Err(_) => Err(gone("doesn't answer.")),
        }
    }
}

async fn pass_on(
    stream: &mut Box<dyn Stream>,
    mut place: impl Stream,
    asked: &Asked,
    rest: &[u8],
) -> io::Result<()> {
    match &asked.head {
        Some(head) => place.write_all(head.as_bytes()).await?,
        None => stream.write_all(CONNECTED).await?,
    }
    place.write_all(rest).await?;
    copy_bidirectional(stream, &mut place).await.map(drop)
}

/// Or anything else that is answered here.
async fn refuse(stream: &mut (impl AsyncWrite + Unpin), status: &str, why: &str) -> io::Result<()> {
    let length = why.len();
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{why}"
    );
    stream.write_all(answer.as_bytes()).await?;
    stream.shutdown().await
}

/// The head of a request, and what came right after it. `None` if there is no complete one.
pub(crate) async fn read_head(
    stream: &mut (impl AsyncRead + Unpin),
) -> io::Result<Option<(String, Vec<u8>)>> {
    let mut read = Vec::with_capacity(1024);
    loop {
        if let Some(end) = read.windows(4).position(|part| part == b"\r\n\r\n") {
            let rest = read.split_off(end + 4);
            return Ok(String::from_utf8(read).ok().map(|head| (head, rest)));
        }
        if read.len() > LONGEST_HEAD || stream.read_buf(&mut read).await? == 0 {
            return Ok(None);
        }
    }
}

fn understood(head: &str) -> Option<Asked> {
    let (first, fields) = head.split_once("\r\n")?;
    let mut words = first.split(' ');
    let (method, target, version) = (words.next()?, words.next()?, words.next()?);
    if !version.starts_with("HTTP/1.") || words.next().is_some() {
        return None;
    }
    if method == "CONNECT" {
        let (host, port) = target.rsplit_once(':')?;
        return Some(Asked { host: plain_name(host), port: port.parse().ok()?, head: None });
    }
    let url: Url = target.parse().ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let (host, port) = (plain_name(url.host_str()?), url.port_or_known_default()?);
    let path = url.query().map_or_else(|| url.path().to_owned(), |query| format!("{}?{query}", url.path()));
    let place = url.host_str().unwrap_or_default();
    let place = url.port().map_or_else(|| place.to_owned(), |port| format!("{place}:{port}"));
    // One request for each connection, or the next one could name another place.
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {place}\r\nConnection: close\r\n");
    for field in fields.split("\r\n").filter(|field| !field.is_empty()) {
        let name = field.split_once(':')?.0.to_ascii_lowercase();
        if !OURS.contains(&name.as_str()) {
            head += field;
            head += "\r\n";
        }
    }
    Some(Asked { host, port, head: Some(head + "\r\n") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tunnel_names_its_place() {
        let asked = |head: &str| understood(head).map(|asked| (asked.host, asked.port));
        let expected = |host: &str, port| Some((host.to_owned(), port));
        assert_eq!(asked("CONNECT A.dev.:443 HTTP/1.1\r\nHost: x\r\n\r\n"), expected("a.dev", 443));
        assert_eq!(asked("CONNECT [::1]:80 HTTP/1.1\r\n\r\n"), expected("::1", 80));
        for bad in [
            "CONNECT a.dev HTTP/1.1\r\n\r\n",
            "GET / HTTP/1.1\r\n\r\n",
            "GET https://a.dev/ HTTP/1.1\r\n\r\n",
        ] {
            assert_eq!(asked(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_plain_request_is_passed_on_without_what_was_meant_for_the_proxy() {
        let head = "GET http://a.dev:81/x?y=1 HTTP/1.1\r\nHost: evil.dev\r\nProxy-Authorization: secret\r\n\
                    Connection: keep-alive\r\nAccept: */*\r\n\r\n";
        let asked = understood(head).unwrap();
        assert_eq!((asked.host.as_str(), asked.port), ("a.dev", 81));
        let expected = "GET /x?y=1 HTTP/1.1\r\nHost: a.dev:81\r\nConnection: close\r\nAccept: */*\r\n\r\n";
        assert_eq!(asked.head.unwrap(), expected);
    }
}
