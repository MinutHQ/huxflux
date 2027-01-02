use std::path::PathBuf;

use axum::{
    Extension, Router,
    body::{Body, to_bytes},
    http::{Request, Response, StatusCode, header::AUTHORIZATION},
};
use huxflux_access::add_client;
use huxflux_files::{Files, Limits, Who, use_file};
use huxflux_kernel::{Error, FileHash, MachineId, Result};
use huxflux_machines::Listener;
use huxflux_policy::Caller;
use huxflux_protocol::RunnerEvent;
use huxflux_store::Tx;
use huxflux_web::Web;
use jiff::Timestamp;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

pub(crate) const DAY_MS: i64 = 24 * 60 * 60 * 1000;
pub(crate) const LIMITS: Limits = Limits { max_file: 5 * 1024 * 1024, max_total: 8 * 1024 * 1024 };

struct Nobody;

impl Listener for Nobody {
    fn received(&self, _: &mut Tx<'_>, _: MachineId, _: &RunnerEvent) -> Result<()> {
        Ok(())
    }
}

pub(crate) struct Hub {
    pub(crate) inner: huxflux_testkit::Hub,
    pub(crate) files: Files,
    pub(crate) folder: TempDir,
    pub(crate) user: String,
    pub(crate) machine: (MachineId, String),
}

pub(crate) async fn hub() -> Hub {
    let migrations = [
        huxflux_policy::MIGRATIONS,
        huxflux_access::MIGRATIONS,
        huxflux_machines::MIGRATIONS,
        huxflux_files::MIGRATIONS,
    ];
    let inner = huxflux_testkit::hub(&migrations, Nobody);
    let folder = TempDir::new().unwrap();
    let files = Files::open(folder.path(), LIMITS).unwrap();
    let (_, user) = inner.write(|tx| add_client(tx, Caller::User, "app")).await.unwrap();
    let machine = inner.pair_with_token().await;
    Hub { inner, files, folder, user, machine }
}

impl Hub {
    pub(crate) async fn ask(&self, token: &str, request: Request<Body>) -> Response<Body> {
        let (routes, _) = huxflux_files::routes().split_for_parts();
        let web = Web::new(self.inner.store.clone());
        let routes: Router = routes.layer(Extension(self.files.clone())).with_state(web);
        let (mut parts, body) = request.into_parts();
        parts.headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
        routes.oneshot(Request::from_parts(parts, body)).await.unwrap()
    }

    /// The size and whether it is complete, or the code of an error.
    pub(crate) async fn start(&self, token: &str, hash: FileHash, size: u64) -> Result<(u64, bool), String> {
        let content = json!({ "files": [{ "hash": hash, "size": size }] }).to_string();
        let request = Request::post("/v1/uploads").body(content.into()).unwrap();
        let mut answer = json_of(self.ask(token, request).await).await?;
        Ok(progress(&answer["files"][0].take()))
    }

    pub(crate) async fn send(
        &self,
        token: &str,
        hash: FileHash,
        range: &str,
        content: &[u8],
    ) -> Result<(u64, bool), String> {
        let request = Request::put(format!("/v1/uploads/{hash}")).header("content-range", range);
        let request = request.body(content.to_vec().into()).unwrap();
        Ok(progress(&json_of(self.ask(token, request).await).await?))
    }

    pub(crate) async fn upload(&self, token: &str, content: &[u8]) -> FileHash {
        let (hash, size) = (FileHash::of(content), content.len());
        assert_eq!(self.start(token, hash, size as u64).await, Ok((0, false)));
        let range = format!("bytes 0-{}/{size}", size - 1);
        assert_eq!(self.send(token, hash, &range, content).await, Ok((size as u64, true)));
        hash
    }

    pub(crate) async fn get(&self, token: &str, hash: FileHash) -> (u16, Vec<u8>) {
        let request = Request::get(format!("/v1/files/{hash}")).body(Body::empty()).unwrap();
        let response = self.ask(token, request).await;
        (response.status().as_u16(), bytes(response).await)
    }

    pub(crate) async fn keep(&self, hash: FileHash, used_by: &'static str) -> Result<(), Error> {
        self.inner.write(move |tx| use_file(tx, Who::User, hash, &[Who::User], used_by).map(drop)).await
    }

    pub(crate) async fn clean(&self, after_ms: i64) {
        let now = Timestamp::now().as_millisecond() + after_ms;
        self.files.remove_unused(&self.inner.store, now).await.unwrap();
    }

    /// The names of all files on disk, sorted.
    pub(crate) async fn on_disk(&self) -> Vec<String> {
        let mut names = Vec::new();
        for folder in [self.folder.path().to_owned(), self.unfinished()] {
            let mut entries = tokio::fs::read_dir(folder).await.unwrap();
            while let Some(entry) = entries.next_entry().await.unwrap() {
                if entry.file_type().await.unwrap().is_file() {
                    names.push(entry.file_name().into_string().unwrap());
                }
            }
        }
        names.sort();
        names
    }

    pub(crate) fn unfinished(&self) -> PathBuf {
        self.folder.path().join("unfinished")
    }
}

fn progress(upload: &Value) -> (u64, bool) {
    (upload["received"].as_u64().unwrap(), upload["present"].as_bool().unwrap())
}

pub(crate) async fn bytes(response: Response<Body>) -> Vec<u8> {
    to_bytes(response.into_body(), usize::MAX).await.unwrap().to_vec()
}

async fn json_of(response: Response<Body>) -> Result<Value, String> {
    let status = response.status();
    let content: Value = serde_json::from_slice(&bytes(response).await).unwrap();
    if status == StatusCode::OK {
        Ok(content)
    } else {
        Err(content["error"]["code"].as_str().unwrap().into())
    }
}
