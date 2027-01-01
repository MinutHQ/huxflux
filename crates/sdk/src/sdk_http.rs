//! Clients for HTTP, which trust what the system trusts, and reading their answers.

use std::{io, time::Duration};

use bytes::Bytes;
use http_body_util::{BodyExt, combinators::UnsyncBoxBody};
use hyper::StatusCode;
use reqwest::{Client, redirect::Policy};
use tokio::time::timeout;

use crate::sdk_problem::{Failure, Problem, Result};

pub(crate) type Content = UnsyncBoxBody<Bytes, io::Error>;

pub(crate) const TOO_SLOW: &str = "hub_too_slow";
/// Of an answer that is kept in memory.
const LARGEST: usize = 64 * 1024 * 1024;
const TO_CONNECT: Duration = Duration::from_secs(10);

/// `is_near` is for this computer, which no proxy can reach.
pub(crate) fn client(is_near: bool) -> Result<Client> {
    // A hub never sends an app elsewhere, and its token must not go there.
    let client = Client::builder().connect_timeout(TO_CONNECT).redirect(Policy::none());
    let client = if is_near { client.no_proxy() } else { client };
    #[cfg(target_os = "android")]
    let client = client.tls_certs_only(system_certificates());
    client.build().map_err(Problem::internal)
}

/// The usual way asks the Java side of Android, which each app would have to prepare first.
#[cfg(target_os = "android")]
fn system_certificates() -> Vec<reqwest::Certificate> {
    // The first is newer: since Android 14, updates come with the Play system.
    ["/apex/com.android.conscrypt/cacerts", "/system/etc/security/cacerts"]
        .into_iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .map(|files| {
            files
                .filter_map(|file| {
                    reqwest::Certificate::from_pem(&std::fs::read(file.ok()?.path()).ok()?).ok()
                })
                .collect::<Vec<_>>()
        })
        .find(|all| !all.is_empty())
        .unwrap_or_default()
}

pub(crate) fn too_slow() -> Failure {
    Failure::NoAnswer(Problem::new(TOO_SLOW, "The hub takes too long to answer."))
}

fn cut_off(error: &io::Error) -> Failure {
    Failure::NoAnswer(Problem::unavailable(error))
}

/// The next piece, or `None` at the end. `silence` is how long it can take.
pub(crate) async fn next_piece(body: &mut Content, silence: Duration) -> Result<Option<Bytes>, Failure> {
    loop {
        let frame = timeout(silence, body.frame()).await;
        let Some(frame) = frame.map_err(|_| too_slow())? else {
            return Ok(None);
        };
        if let Ok(piece) = frame.map_err(|error| cut_off(&error))?.into_data() {
            return Ok(Some(piece));
        }
    }
}

pub(crate) async fn collect(mut body: Content, silence: Duration) -> Result<Bytes, Failure> {
    let mut all = Vec::new();
    while let Some(piece) = next_piece(&mut body, silence).await? {
        if all.len() + piece.len() > LARGEST {
            let text = "The answer is too large for this device.";
            return Err(Failure::Refused(StatusCode::PAYLOAD_TOO_LARGE, Problem::new("too_large", text)));
        }
        all.extend_from_slice(&piece);
    }
    Ok(all.into())
}
