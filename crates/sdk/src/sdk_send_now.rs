//! Commands that must not be saved on this device, such as a password for an agent.

use hyper::Method;
use tokio::time::{sleep, timeout};

use crate::{
    sdk_keys::{encode, random},
    sdk_outbox::{KEY, method_of, unknown_outcome},
    sdk_problem::{Failure, Problem, Result},
    sdk_timing::Timing,
    sdk_ways::{Ask, Ways},
};

/// After these, something is wrong that won't pass while the user waits.
const MOST_FAILURES: u32 = 5;

/// Without a connection it fails at once. If the answer is lost, the same is sent again for as long as the user can be
/// expected to wait.
pub(crate) async fn send_now(
    ways: &Ways,
    timing: Timing,
    method: &str,
    path: String,
    body: Option<String>,
) -> Result<String> {
    let method = method_of(method, &path)?;
    let (key, body) = (encode(&random::<16>()?), bytes::Bytes::from(body.unwrap_or_default()));
    let mut way = ways.way_now().await?;
    let sending = async {
        let mut failures = 0;
        loop {
            let mut ask = Ask::get(path.clone()).with(KEY, &key)?;
            (ask.method, ask.body) = (Method::clone(&method), body.clone());
            match ways.ask_over(way, ask).await {
                Ok(answer) => return Ok(String::from_utf8_lossy(&answer).into_owned()),
                Err(Failure::Refused(status, problem)) if !status.is_server_error() => return Err(problem),
                // The hub may have got it.
                Err(_) if failures >= MOST_FAILURES => return Err(unknown_outcome()),
                Err(_) => {}
            }
            sleep(timing.wait_after(failures)).await;
            failures += 1;
            way = ways.opened().await.ok_or_else(unknown_outcome)?;
        }
    };
    timeout(timing.answer, sending).await.unwrap_or_else(|_| Err::<_, Problem>(unknown_outcome()))
}
