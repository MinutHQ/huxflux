use std::time::Duration;

use huxflux_kernel::{Error, Result};
use huxflux_notifications::Failure;
use reqwest::{Client, RequestBuilder, Response, StatusCode, header::RETRY_AFTER, redirect::Policy};

/// With a success, it says that nothing was sent. Only our own push service does that.
const SKIPPED: &str = "push-skipped";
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
        _ if status.is_success() && response.headers().contains_key(SKIPPED) => {
            Err(Failure::Skipped { message: "The push service has sent too many lately.".into() })
        }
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
