use std::{
    collections::HashMap,
    env::consts,
    fmt::Display,
    sync::{Arc, Mutex},
};

use axum::{Router, extract::Path, http::StatusCode, routing::get};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use huxflux_kernel::FileHash;
use minisign::{KeyAlgorithm, KeyPair};
use serde_json::{Value, json};
use tar::{Builder, Header};
use tokio::net::TcpListener;
use url::Url;

/// A place with new versions of Huxflux, and the key that signs them.
pub struct Releases {
    pub place: Url,
    pair: KeyPair,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl Releases {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let place = format!("http://{}/", listener.local_addr().unwrap()).parse().unwrap();
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let served = Arc::clone(&files);
        let answer = move |Path(path): Path<String>| async move {
            served.lock().unwrap().get(&path).cloned().ok_or(StatusCode::NOT_FOUND)
        };
        let router = Router::new().route("/{*path}", get(answer));
        tokio::spawn(async move { axum::serve(listener, router).await });
        let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        Self { place, pair, files }
    }

    pub fn key(&self) -> String {
        self.pair.pk.to_base64()
    }

    /// Releases these files as a version for this kind of computer.
    pub fn publish(&self, channel: &str, version: &str, programs: &[(&str, &[u8])]) {
        self.announce(channel, &self.describe(channel, version, &archive(programs)));
    }

    /// Uploads an archive, and returns what would be said about it.
    pub fn describe(&self, channel: &str, version: &str, archive: &[u8]) -> Value {
        let name = format!("huxflux-{version}.tar.gz");
        self.put(&format!("server-{channel}/{name}"), archive);
        let hash = FileHash::of(archive);
        json!({
            "version": version,
            "channel": channel,
            "released_at": "2026-01-02T03:04:05Z",
            "notes": [{ "title": "Faster", "text": format!("Version {version} starts sooner.") }],
            "programs": {
                (format!("{}-{}", consts::OS, consts::ARCH)): { "url": name, "size": archive.len(), "sha256": hash }
            },
        })
    }

    /// Signs it, and makes it the newest of that channel.
    pub fn announce(&self, channel: &str, release: &impl Display) {
        let content = release.to_string();
        // Wrapped, because what signs the real ones does so too.
        let signature = STANDARD.encode(self.sign(content.as_bytes()));
        self.put(&format!("server-{channel}/release.json"), content.as_bytes());
        self.put(&format!("server-{channel}/release.json.sig"), signature.as_bytes());
    }

    pub fn sign(&self, content: &[u8]) -> String {
        minisign::sign(None, &self.pair.sk, content, None, None).unwrap().into_string()
    }

    /// Without signing anything.
    pub fn put(&self, path: &str, content: &[u8]) {
        self.files.lock().unwrap().insert(path.to_owned(), content.to_owned());
    }
}

/// Packs programs the way a release does.
pub fn archive(programs: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (name, content) in programs {
        let mut header = Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o755);
        builder.append_data(&mut header, name, *content).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}
