use std::time::Duration;

use huxflux_commonartifacts::{Code, Refusal};
use reqwest::{RequestBuilder, Response};
use serde::de::DeserializeOwned;

use crate::outbound_trouble::{Outcome, Trouble};

/// More than a page of the longest comments.
const MOST_BYTES: usize = 16 * 1024 * 1024;
pub const LONGEST: Duration = Duration::from_secs(20);

/// Sends it. Only a success is an answer.
pub async fn answer(request: RequestBuilder) -> Outcome<Response> {
    let response = request.send().await.map_err(|error| {
        // Without the address, which can have an ID that is secret.
        tracing::info!("another server can't be reached: {}", error.without_url());
        Trouble::Unavailable
    })?;
    judged(response).await
}

pub async fn judged(response: Response) -> Outcome<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    if status.is_redirection() {
        return Err(Trouble::Broken("it sends this hub somewhere else."));
    }
    let refusal = limited(response).await.ok().and_then(|text| serde_json::from_slice::<Refusal>(&text).ok());
    let code = Code::read(status.as_u16(), refusal.as_ref().map(|refusal| refusal.code.as_str()));
    let Some(code) = code.filter(|code| *code != Code::Internal) else { return Err(Trouble::Unavailable) };
    Err(Trouble::Refused(code))
}

/// The whole answer, unless it is too large.
pub async fn limited(mut response: Response) -> Outcome<Vec<u8>> {
    let mut text = Vec::new();
    while let Some(piece) = response.chunk().await.map_err(|_| Trouble::Unavailable)? {
        if text.len() + piece.len() > MOST_BYTES {
            return Err(Trouble::Broken("its answer is too large."));
        }
        text.extend_from_slice(&piece);
    }
    Ok(text)
}

pub async fn read<T: DeserializeOwned>(response: Response) -> Outcome<T> {
    let text = limited(response).await?;
    let text = if text.is_empty() { b"null".as_slice() } else { &text };
    serde_json::from_slice(text).map_err(|_| Trouble::Broken("its answer has another form."))
}
