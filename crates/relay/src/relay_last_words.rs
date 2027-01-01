//! What a hub leaves here for its user's devices, in case it goes away. It is encrypted for them, so nobody can read it
//! here. It is kept in memory only.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::{StreamExt, stream};
use huxflux_kernel::{Error, Result, is_protected, is_public};
use reqwest::{
    Client, StatusCode,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use serde::Deserialize;
use serde_json::Value;
use tokio::time::Instant;
use url::{Host, Url};

use crate::relay_guests::Guest;

const MOST_DEVICES: usize = 20;
const MOST_QUIET: usize = 10;
/// As RFC 8030 asks of every push service.
const LARGEST: usize = 4096;
const LONGEST_TEXT: usize = 1000;
/// Of all hubs that are away. Otherwise, strangers could fill the memory of an open relay.
const MOST_KEPT: usize = 20_000;
const TRIES: u32 = 5;
const AT_ONCE: usize = 32;
const LONGEST_CALL: Duration = Duration::from_secs(10);
/// A day, as the hub asks for its other messages.
const KEEP_S: &str = "86400";
/// A hub that stays away for longer can't take its message back.
const REMEMBERED: Duration = Duration::from_hours(7 * 24);

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct LastWords {
    /// Given back to the hub, so that it can take the message back.
    mark: String,
    /// After this, push services don't accept the hub's signature any more.
    until_ms: i64,
    /// When nothing may be shown.
    #[serde(default)]
    quiet: Vec<(i64, i64)>,
    messages: Vec<Message>,
}

/// A request to a push service, as the hub would have sent it.
#[derive(Clone, Debug, Deserialize)]
struct Message {
    url: Url,
    authorization: String,
    topic: String,
    key: String,
    body: String,
}

impl LastWords {
    /// `None` if the hub talks about something else. Without words, nobody hears anything.
    pub(crate) fn read(text: &str) -> Option<Self> {
        let words = serde_json::from_str::<Value>(text).ok()?.get_mut("last_words")?.take();
        let words = serde_json::from_value::<Self>(words).ok().filter(Self::is_right);
        Some(words.unwrap_or_default())
    }

    fn is_right(&self) -> bool {
        self.mark.len() <= LONGEST_TEXT
            && self.messages.len() <= MOST_DEVICES
            && self.quiet.len() <= MOST_QUIET
            && self.messages.iter().all(Message::is_right)
    }

    fn may_be_sent(&self, now_ms: i64) -> bool {
        now_ms < self.until_ms && !self.quiet.iter().any(|(from, to)| (*from..*to).contains(&now_ms))
    }
}

impl Message {
    fn is_right(&self) -> bool {
        let texts = [self.url.as_str(), &self.authorization, &self.topic, &self.key];
        is_protected(&self.url)
            && self.authorization.starts_with("vapid ")
            && texts.iter().all(|text| text.len() <= LONGEST_TEXT)
            && self.body.len() <= LARGEST * 2
    }
}

/// A hub that isn't connected.
struct Absent {
    guest: Option<Guest>,
    since: Instant,
    words: LastWords,
    tries: u32,
    is_told: bool,
}

/// How a hub that left something comes back.
#[derive(Default)]
pub(crate) struct Back {
    /// Its words, if nobody has heard them.
    pub(crate) words: LastWords,
    /// The mark of those that its devices may have got.
    pub(crate) told: Option<String>,
}

pub(crate) struct Absences {
    after: Option<Duration>,
    /// Also to push services in the relay's own network.
    anywhere: bool,
    away: Mutex<HashMap<String, Absent>>,
}

impl Absences {
    /// Without `after`, nobody is ever told.
    pub(crate) fn new(after: Option<Duration>, anywhere: bool) -> Self {
        Self { after, anywhere, away: Mutex::default() }
    }

    fn client(&self) -> Result<Client> {
        let client = Client::builder()
            .timeout(LONGEST_CALL)
            .user_agent("huxflux-relay")
            // A redirect, or a proxy, would lead to an address that nobody checked.
            .redirect(Policy::none())
            .no_proxy();
        let client = if self.anywhere { client } else { client.dns_resolver(PublicNames) };
        client.build().map_err(Error::internal)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Absent>> {
        self.away.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn left(&self, address: &str, guest: Option<Guest>, words: LastWords) {
        if self.after.is_some() && !words.messages.is_empty() {
            let mut away = self.lock();
            let kept: usize = away.values().map(|absent| absent.words.messages.len()).sum();
            if kept < MOST_KEPT {
                let absent = Absent { guest, since: Instant::now(), words, tries: 0, is_told: false };
                away.insert(address.to_owned(), absent);
            }
        }
    }

    pub(crate) fn back(&self, address: &str) -> Back {
        match self.lock().remove(address) {
            Some(Absent { is_told: true, words, .. }) => {
                Back { told: Some(words.mark), words: LastWords::default() }
            }
            Some(absent) => Back { words: absent.words, told: None },
            None => Back::default(),
        }
    }

    /// Sends what it is time for. Call it often.
    pub(crate) async fn tell(&self, now_ms: i64) -> Result<()> {
        let Some(after) = self.after else { return Ok(()) };
        let due = self.due(after, now_ms);
        if due.is_empty() {
            return Ok(());
        }
        let client = self.client()?;
        let sending = due.into_iter().map(async |(address, message)| {
            let is_done = self.send(&client, &message).await;
            (address, message.url, is_done)
        });
        let mut sent = stream::iter(sending).buffer_unordered(AT_ONCE);
        while let Some((address, url, is_done)) = sent.next().await {
            if is_done && let Some(absent) = self.lock().get_mut(&address) {
                absent.words.messages.retain(|message| message.url != url);
            }
        }
        Ok(())
    }

    fn due(&self, after: Duration, now_ms: i64) -> Vec<(String, Message)> {
        let mut due = Vec::new();
        self.lock().retain(|address, absent| {
            let is_signed_out = absent.guest.as_ref().is_some_and(|guest| guest.ended().is_cancelled());
            if is_signed_out || absent.since.elapsed() > REMEMBERED {
                return false;
            }
            if absent.since.elapsed() >= after && absent.tries < TRIES && absent.words.may_be_sent(now_ms) {
                absent.tries += 1;
                // Before it is sent, because the hub can come back in that moment.
                absent.is_told = true;
                due.extend(absent.words.messages.iter().map(|message| (address.clone(), message.clone())));
            }
            if absent.tries >= TRIES || now_ms >= absent.words.until_ms {
                absent.words.messages.clear();
            }
            absent.is_told || !absent.words.messages.is_empty()
        });
        due
    }

    /// Whether another try would change nothing.
    async fn send(&self, client: &Client, message: &Message) -> bool {
        let is_open = match message.url.host() {
            Some(Host::Ipv4(host)) => is_public(host.into()),
            Some(Host::Ipv6(host)) => is_public(host.into()),
            Some(Host::Domain(_)) => true,
            None => false,
        };
        let Ok(body) = BASE64_STANDARD.decode(&message.body) else { return true };
        if !(is_open || self.anywhere) || body.len() > LARGEST {
            return true;
        }
        let request = client
            .post(message.url.clone())
            .header("authorization", &message.authorization)
            .header("ttl", KEEP_S)
            .header("urgency", "high")
            .header("topic", &message.topic)
            .header("idempotency-key", &message.key)
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .body(body);
        // Without the address in the log, which works like a password.
        match request.send().await.map(|response| response.status()) {
            Ok(StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS) | Err(_) => false,
            Ok(status) => !status.is_server_error(),
        }
    }
}

/// Only finds addresses on the internet, so that no hub can reach into the relay's own network.
struct PublicNames;

impl Resolve for PublicNames {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?.map(|address| address.ip());
            let found: Vec<IpAddr> = found.filter(|address| is_public(*address)).collect();
            if found.is_empty() {
                return Err("this name leads nowhere on the internet".into());
            }
            let found: Addrs = Box::new(found.into_iter().map(|address| SocketAddr::new(address, 0)));
            Ok(found)
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn words(url: &str, change: impl FnOnce(&mut Value)) -> LastWords {
        let message =
            json!({ "url": url, "authorization": "vapid t=a", "topic": "t", "key": "k", "body": "YQ==" });
        let mut words =
            json!({ "mark": "m", "until_ms": 1000, "quiet": [[200, 300]], "messages": [message] });
        change(&mut words);
        LastWords::read(&json!({ "last_words": words }).to_string()).unwrap()
    }

    #[test]
    fn nothing_is_shown_in_quiet_hours_or_when_it_is_too_late() {
        let words = words("https://push.example/1", |_| {});
        for (now_ms, expected) in [(0, true), (199, true), (200, false), (300, true), (1000, false)] {
            assert_eq!(words.may_be_sent(now_ms), expected, "{now_ms}");
        }
    }

    #[test]
    fn only_a_message_for_a_push_service_is_kept() {
        assert!(LastWords::read(r#"{"name":"laptop"}"#).is_none(), "about something else");
        assert!(LastWords::read(r#"{"last_words":null}"#).unwrap().messages.is_empty());
        let kept = |url: &str, change: fn(&mut Value)| words(url, change).messages.len();
        assert_eq!(kept("https://push.example/1", |_| {}), 1);
        assert_eq!(kept("http://push.example/1", |_| {}), 0);
        assert_eq!(
            kept("https://a.dev", |words| words["messages"][0]["authorization"] = "Bearer x".into()),
            0
        );
        assert_eq!(kept("https://a.dev", |words| words["messages"][0]["body"] = "a".repeat(9000).into()), 0);
        let many = |words: &mut Value| words["messages"] = vec![words["messages"][0].clone(); 21].into();
        assert_eq!(kept("https://a.dev", many), 0);
    }

    #[tokio::test]
    async fn no_hub_reaches_into_the_network_of_the_relay() {
        let absences = Absences::new(Some(Duration::ZERO), false);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        for host in ["127.0.0.1", "localhost"] {
            absences.left(host, None, words(&format!("http://{host}:{port}"), |_| {}));
        }
        absences.tell(0).await.unwrap();
        let came = tokio::time::timeout(Duration::from_millis(100), listener.accept()).await;
        assert!(came.is_err(), "{came:?}");
    }
}
