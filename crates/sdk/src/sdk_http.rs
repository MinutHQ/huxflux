//! Clients for HTTP, which trust what the system trusts.

use std::time::Duration;

use reqwest::{Client, redirect::Policy};

use crate::sdk_problem::{Problem, Result};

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
