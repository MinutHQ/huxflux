use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::StreamExt;
use huxflux_kernel::{Error, Result};
use huxflux_protocol::SignedRelease;
use minisign_verify::{PublicKey, Signature};
use reqwest::{Client, Response, StatusCode};
use url::Url;

use crate::releases_release::{Channel, Release};

const LARGEST_RELEASE: u64 = 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(30);

/// Who may make releases.
#[derive(Clone, Debug)]
pub struct Key(PublicKey);

impl Key {
    pub fn new(text: &str) -> Result<Self> {
        let key = PublicKey::from_base64(text.trim());
        Ok(Self(key.map_err(|_| Error::invalid("invalid_key", "This isn't a key for releases."))?))
    }

    /// `signature` can be wrapped in Base64 once more, as the desktop app's program for signing does.
    fn has_signed(&self, content: &[u8], signature: &str) -> bool {
        let inside = STANDARD.decode(signature.trim()).ok().and_then(|text| String::from_utf8(text).ok());
        let signature = Signature::decode(inside.as_deref().unwrap_or(signature));
        signature.is_ok_and(|signature| self.0.verify(content, &signature, false).is_ok())
    }
}

/// Where new versions come from.
#[derive(Clone, Debug)]
pub struct Source {
    http: Client,
    /// Has a folder for each channel, such as `server-stable`.
    place: Url,
    /// One is enough, so that a new key can take over from an old one.
    keys: Vec<Key>,
}

impl Source {
    pub fn new(mut place: Url, keys: Vec<Key>) -> Result<Self> {
        let is_here = ["127.0.0.1", "[::1]", "localhost"].contains(&place.host_str().unwrap_or_default());
        if place.scheme() != "https" && !is_here {
            return Err(Error::invalid("invalid_source", "The address for updates must start with https."));
        }
        if !place.path().ends_with('/') {
            place.set_path(&format!("{}/", place.path()));
        }
        let http = Client::builder()
            .https_only(!is_here)
            .connect_timeout(PATIENCE)
            .read_timeout(PATIENCE)
            .user_agent("huxflux")
            .build()?;
        Ok(Self { http, place, keys })
    }

    /// The newest version, if anything was ever released there. Also as it was signed.
    pub async fn newest(&self, channel: Channel) -> Result<Option<(Release, SignedRelease)>> {
        let place = self.place(channel)?;
        let Some(content) = self.small(place.join("release.json")?).await? else { return Ok(None) };
        let Some(signature) = self.small(place.join("release.json.sig")?).await? else {
            return Err(not_signed());
        };
        let text = |bytes| String::from_utf8(bytes).map_err(|_| not_signed());
        let signed = SignedRelease { content: text(content)?, signature: text(signature)? };
        let release = self.read(&signed)?;
        if release.channel != channel {
            return Err(Error::conflict("wrong_channel", "The update is from another channel."));
        }
        Ok(Some((release, signed)))
    }

    /// Checks who made it.
    pub fn read(&self, signed: &SignedRelease) -> Result<Release> {
        if !self.keys.iter().any(|key| key.has_signed(signed.content.as_bytes(), &signed.signature)) {
            return Err(not_signed());
        }
        Ok(serde_json::from_str(&signed.content)?)
    }

    /// Where the files of a channel are.
    pub(crate) fn place(&self, channel: Channel) -> Result<Url> {
        Ok(self.place.join(&format!("server-{}/", channel.name()))?)
    }

    async fn small(&self, url: Url) -> Result<Option<Vec<u8>>> {
        let answer = self.get(url).await?;
        if answer.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let mut answer = checked(&answer).map(|()| answer)?.bytes_stream();
        let mut content = Vec::new();
        while let Some(part) = answer.next().await {
            content.extend(part.map_err(|error| unreachable(&error))?);
            if content.len() as u64 > LARGEST_RELEASE {
                return Err(Error::conflict(
                    "update_unreadable",
                    "The description of the update is too long.",
                ));
            }
        }
        Ok(Some(content))
    }

    pub(crate) async fn get(&self, url: Url) -> Result<Response> {
        self.http.get(url).send().await.map_err(|error| unreachable(&error))
    }
}

pub(crate) fn checked(answer: &Response) -> Result<()> {
    if answer.status().is_success() {
        return Ok(());
    }
    Err(Error::conflict("updates_unreachable", format!("The server for updates said {}.", answer.status())))
}

pub(crate) fn unreachable(error: &reqwest::Error) -> Error {
    tracing::debug!("no answer about updates: {error}");
    Error::conflict("updates_unreachable", "The server for updates can't be reached.")
}

fn not_signed() -> Error {
    Error::conflict("not_signed", "The update isn't signed by the makers of Huxflux, so it is not used.")
}
