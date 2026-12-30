use std::{net::IpAddr, time::Duration};

use huxflux_kernel::{Error, Result};
use huxflux_notifications::Failure;
use reqwest::{Client, RequestBuilder, Response, StatusCode, header::RETRY_AFTER, redirect::Policy};
use url::{Host, Url};

const LONGEST: Duration = Duration::from_secs(6);

pub(crate) fn client() -> Result<Client> {
    // A redirect would take the message to an address that nobody checked.
    let client = Client::builder().timeout(LONGEST).redirect(Policy::none()).user_agent("huxflux");
    client.build().map_err(Error::internal)
}

pub(crate) async fn send(request: RequestBuilder) -> Result<(), Failure> {
    match request.send().await {
        Ok(response) => judge(&response),
        // Without the address, which works like a password.
        Err(error) => Err(Failure::Later { message: error.without_url().to_string(), after_ms: None }),
    }
}

fn judge(response: &Response) -> Result<(), Failure> {
    let status = response.status();
    let message = format!("The other side answered {status}.");
    match status {
        _ if status.is_success() => Ok(()),
        StatusCode::NOT_FOUND | StatusCode::GONE => Err(Failure::Gone),
        StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS => {
            Err(Failure::Later { message, after_ms: wait(response) })
        }
        _ if status.is_server_error() => Err(Failure::Later { message, after_ms: wait(response) }),
        _ => Err(Failure::Refused { message }),
    }
}

/// In seconds. Few services give a date, and then the usual wait is fine.
fn wait(response: &Response) -> Option<i64> {
    let seconds: i64 = response.headers().get(RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()?;
    seconds.checked_mul(1000)
}

pub(crate) fn invalid(message: &str) -> Error {
    Error::invalid("invalid_address", message)
}

/// Only encrypted, except to this computer.
pub(crate) fn is_safe(url: &Url) -> bool {
    let is_local = match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(address)) => IpAddr::V4(address).is_loopback(),
        Some(Host::Ipv6(address)) => IpAddr::V6(address).is_loopback(),
        None => false,
    };
    url.scheme() == "https" || (url.scheme() == "http" && is_local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_encrypted_or_on_this_computer() {
        for (url, expected) in [
            ("https://push.example/1", true),
            ("http://127.0.0.1:8080/1", true),
            ("http://[::1]/1", true),
            ("http://localhost/1", true),
            ("http://push.example/1", false),
            ("http://localhost.example/1", false),
            ("ftp://127.0.0.1/1", false),
        ] {
            assert_eq!(is_safe(&Url::parse(url).unwrap()), expected, "{url}");
        }
    }
}
